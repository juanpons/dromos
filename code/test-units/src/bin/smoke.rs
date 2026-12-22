//! The coder's smoke test: a first unit that tries each part of the kernel once and says what
//! it saw. It is no scenario of the behaviour specs; those are the tester's.
//!
//! As the first unit it creates a second from its own image, which calls it, passes it a
//! capability, and counts in memory they share until it is ended. Further units fault, each
//! in its own way, and the first unit receives what the kernel says of them (FS-45). Last it
//! calls itself, from threads of its own, through all that area 1.4 asks of a call; and it
//! has units take memory until refused, spin against their shares, and create and end units
//! in a loop, reading their accounts as area 1.5 has them. Then units with lineage identities,
//! labels and clearances call each other, fault, create units and drop labels, and tell the
//! first unit the stamps they saw, as area 1.6 has them. Last, for area 1.7, units fault in one
//! thread while another counts, a bystander is answered while units fault and while a unit
//! makes seeded system calls, and a unit without the console tries to be heard. For area 1.8
//! units break their image's rights, touch ports and fill registers; images made to deceive
//! are refused; and each call whose work grows with what it is asked is made at its largest,
//! while the kernel, in a build with test seams, says how long it was away at most.
//!
//! Built with `DROMOS_PANIC` set (`PANIC=... test/boot.sh`) it does none of this: it has the
//! kernel stop, in the way the variable names, and the kernel's panic must be the last line.

#![no_std]
#![no_main]

use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
use unit::abi::{self, Buffer, Call, CreateUnit, Fault, Message, Pass, Receive, Stamp, first, right};
use unit::println;

const SHARED: u64 = 0x4000_0000;

fn counter() -> u64 {
    // SAFETY: the page at SHARED is mapped before this is called.
    unsafe { read_volatile(SHARED as *const u64) }
}

fn marker() -> u64 {
    // SAFETY: as `counter`.
    unsafe { read_volatile((SHARED + 8) as *const u64) }
}

extern "C" fn second() -> ! {
    // SAFETY: the page at SHARED is mapped writable by the first thread before this one starts.
    unsafe { write_volatile((SHARED + 8) as *mut u64, 0x5EC0_17D) };
    loop {
        unit::yield_now();
    }
}

/// What the thread `waiter` is told and what it saw: the handle it waits through, the handle
/// it then serves, how far it is, and the status of its first `receive`.
static THROUGH: AtomicU64 = AtomicU64::new(0);
static SERVED: AtomicU64 = AtomicU64::new(0);
static WAITING: AtomicU64 = AtomicU64::new(0);
static SAW: AtomicU64 = AtomicU64::new(u64::MAX);

/// Waits in `receive` through a capability that is revoked meanwhile (FS-13), then serves
/// one call through one that was not.
extern "C" fn waiter() -> ! {
    let mut receive = Receive {
        buffer: Buffer { bytes: 0, most_bytes: 0, capabilities: 0, most_capabilities: 0 },
        length: 0,
        capability_count: 0,
        reply: 0,
        stamp: Stamp::empty(),
    };
    WAITING.store(1, Relaxed);
    let first = unit::receive(THROUGH.load(Relaxed), &mut receive);
    SAW.store(first.err().map_or(0, |refusal| refusal as u64), Relaxed);
    if unit::receive(SERVED.load(Relaxed), &mut receive).is_ok() {
        let nothing = Message { bytes: 0, length: 0, capabilities: 0, capability_count: 0 };
        let _ = unit::reply(receive.reply, &nothing);
    }
    loop {
        unit::yield_now();
    }
}

/// Two further threads of the first unit for `calls`, each making one system call at a time
/// that the first thread sets it: the call's number, its handle, and the address of its
/// argument. A worker waits in that call while the first thread plays the other side.
static STARTED: AtomicU64 = AtomicU64::new(0);
static JOB: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static NUMBER: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static HANDLE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static STATUS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static SET: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static DONE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

extern "C" fn worker() -> ! {
    let me = STARTED.fetch_add(1, Relaxed) as usize;
    loop {
        let address = JOB[me].swap(0, Relaxed);
        if address == 0 {
            unit::yield_now();
            continue;
        }
        let (status, _) = unit::raw(NUMBER[me].load(Relaxed), HANDLE[me].load(Relaxed), address, 0, 0, 0, 0);
        STATUS[me].store(status, Relaxed);
        DONE[me].fetch_add(1, Relaxed);
    }
}

/// Has a worker make a system call.
fn set(who: usize, number: u64, handle: u64, address: u64) {
    NUMBER[who].store(number, Relaxed);
    HANDLE[who].store(handle, Relaxed);
    SET[who].fetch_add(1, Relaxed);
    JOB[who].store(address, Relaxed);
}

/// Whether the system call a worker was set has returned.
fn returned(who: usize) -> bool {
    DONE[who].load(Relaxed) == SET[who].load(Relaxed)
}

/// Waits for a worker's system call to return: what it was refused with, if it was.
fn result(who: usize) -> Option<abi::Refusal> {
    while !returned(who) {
        unit::yield_now();
    }
    abi::Refusal::from_status(STATUS[who].load(Relaxed))
}

/// Lets every other thread run, so that a worker set a call is in it.
fn pause() {
    for _ in 0..4 {
        unit::yield_now();
    }
}

const NOTHING: Message = Message { bytes: 0, length: 0, capabilities: 0, capability_count: 0 };
const NOWHERE: Buffer = Buffer { bytes: 0, most_bytes: 0, capabilities: 0, most_capabilities: 0 };

fn call_with(send: Message, reply: Buffer) -> Call {
    Call { send, reply, reply_length: 0, reply_capability_count: 0, stamp: Stamp::empty() }
}

fn receive_with(buffer: Buffer) -> Receive {
    Receive { buffer, length: 0, capability_count: 0, reply: 0, stamp: Stamp::empty() }
}

/// The first free slot of the unit's table.
fn free_slot() -> u64 {
    let probe = unit::derive(first::SELF, 0).unwrap();
    let _ = unit::drop_capability(probe);
    probe & 0x7FFF_FFFF
}

/// Receives one call of at most 8 bytes and replies with nothing: whether both went well.
fn serve(endpoint: u64) -> bool {
    let mut bytes = [0u8; 8];
    let mut receive = receive_with(Buffer { bytes: bytes.as_mut_ptr() as u64, most_bytes: 8, ..NOWHERE });
    unit::receive(endpoint, &mut receive).is_ok() && unit::reply(receive.reply, &NOTHING).is_ok()
}

/// A unit that creates an endpoint, passes it to its creator in a call on its handle 0,
/// receives one call on it, and never replies to it: it says so in a second call, or faults.
fn server(faults: bool) {
    let own = unit::create_endpoint(1).unwrap();
    let _ = send_on(0, 0, &[own]);
    let _ = unit::receive(own, &mut receive_with(NOWHERE));
    if faults {
        // SAFETY: none: this is the fault its creator waits for.
        unsafe { read_volatile(UNMAPPED as *const u64) };
    }
    let _ = send_on(0, 0, &[]);
}

/// Area 1.4, with the first unit on both sides of each call: its first thread on one, a
/// worker on the other. What a call delivers (FS-22), who is replied to and how often (FS-23,
/// FS-24), the sizes (FS-25, FS-57), calls no one can answer (FS-27), what a hostile caller
/// or receiver does with its buffers, and that 10,000 calls leave nothing behind.
fn calls() {
    use abi::Refusal::{BadArgument, Ended, NoCapability, TooLarge};
    use abi::call::{CALL, RECEIVE};
    const RW: u64 = right::READ | right::WRITE;
    const STACKS: u64 = 0x5200_0000;
    const AREA: u64 = 0x5400_0000;
    const HOLE: u64 = 0x5500_0000;
    const READS: u64 = 0x5510_0000;
    let mut ids = [0u64; 4];
    let held = |ids: &mut [u64; 4]| unit::read_unit(first::SELF, ids).unwrap().held;
    let mut all = true;
    let e = unit::create_endpoint(first::SELF).unwrap();
    for index in 0..2 {
        let stack = unit::create_memory(first::SELF, 2).unwrap();
        unit::map(stack, STACKS + index * 0x10_0000, RW).unwrap();
        unit::start_thread(first::SELF, worker, STACKS + index * 0x10_0000 + 2 * abi::PAGE).unwrap();
    }
    // Six pages for messages, and one page mapped twice: to write at HOLE, to read at READS.
    let area = unit::create_memory(first::SELF, 6).unwrap();
    unit::map(area, AREA, RW).unwrap();
    let page = unit::create_memory(first::SELF, 1).unwrap();
    let hole = unit::derive(page, RW | right::MAP).unwrap();
    let reads = unit::derive(page, right::READ | right::MAP).unwrap();
    unit::map(hole, HOLE, RW).unwrap();
    unit::map(reads, READS, right::READ).unwrap();
    // SAFETY: every address these are given is in the pages mapped above.
    let byte = |address: u64| unsafe { read_volatile(address as *const u8) };
    let put = |address: u64, value: u8| unsafe { write_volatile(address as *mut u8, value) };

    // Every length, sent from, received at and echoed to addresses that cross pages.
    let mut same = 0;
    for length in 0..=4096u64 {
        let sent = AREA + length * 7 % 4096;
        let taken = AREA + 2 * abi::PAGE + length * 13 % 4096;
        let echoed = AREA + 4 * abi::PAGE + length * 29 % 4096;
        let content = |index: u64| (length * 31 + index * 7) as u8;
        (0..length).for_each(|index| put(sent + index, content(index)));
        put(taken + length, 0xEE);
        put(echoed + length, 0xEE);
        let mut call =
            call_with(Message { bytes: sent, length, ..NOTHING }, Buffer { bytes: echoed, most_bytes: length, ..NOWHERE });
        set(0, CALL, e, &raw mut call as u64);
        let mut receive = receive_with(Buffer { bytes: taken, most_bytes: length, ..NOWHERE });
        let received = unit::receive(e, &mut receive);
        let replied = unit::reply(receive.reply, &Message { bytes: taken, length: receive.length, ..NOTHING });
        let whole = result(0).is_none()
            && received.is_ok()
            && replied.is_ok()
            && receive.length == length
            && call.reply_length == length
            && (0..length).all(|index| byte(taken + index) == content(index) && byte(echoed + index) == content(index))
            && byte(taken + length) == 0xEE
            && byte(echoed + length) == 0xEE;
        same += u64::from(whole);
    }
    println!("smoke: 4,097 calls of 0 to 4,096 bytes across pages, each echoed in its reply: {same} as sent");
    all &= same == 4097;

    // Two callers, replied to in the other order (FS-23, FS-28); a second reply (FS-24).
    let (numbers, mut answers) = ([3u64, 5], [0u64; 2]);
    let mut asked = [0, 1].map(|index| {
        call_with(
            Message { bytes: &raw const numbers[index] as u64, length: 8, ..NOTHING },
            Buffer { bytes: &raw mut answers[index] as u64, most_bytes: 8, ..NOWHERE },
        )
    });
    let number = |value: &u64| Message { bytes: value as *const u64 as u64, length: 8, ..NOTHING };
    let (mut got, mut replies) = ([0u64; 2], [0u64; 2]);
    for who in 0..2 {
        set(who, CALL, e, &raw mut asked[who] as u64);
        pause();
    }
    for index in 0..2 {
        let mut receive = receive_with(Buffer { bytes: &raw mut got[index] as u64, most_bytes: 8, ..NOWHERE });
        let _ = unit::receive(e, &mut receive);
        replies[index] = receive.reply;
    }
    let doubled = [got[0] * 2, got[1] * 2, 14];
    let _ = unit::reply(replies[1], &number(&doubled[1]));
    let other = result(1);
    pause();
    let waits = !returned(0);
    let _ = unit::reply(replies[0], &number(&doubled[0]));
    let own = result(0);
    println!(
        "smoke: two callers received in order {got:?}, replied to in the other: {other:?} and {own:?}, the first waiting meanwhile: {waits}; answers {answers:?}"
    );
    all &= got == numbers && other.is_none() && own.is_none() && waits && answers == [6, 10];
    let again = unit::reply(replies[0], &number(&doubled[1])).err();
    pause();
    let untouched = answers == [6, 10];
    set(0, CALL, e, &raw mut asked[0] as u64);
    let mut receive = receive_with(Buffer { bytes: &raw mut got[0] as u64, most_bytes: 8, ..NOWHERE });
    let _ = unit::receive(e, &mut receive);
    let _ = unit::reply(receive.reply, &number(&doubled[2]));
    let next = result(0);
    println!(
        "smoke: a second reply on a reply handle: {again:?}, nothing delivered: {untouched}; the caller's next call: {next:?}, answered {}",
        answers[0]
    );
    all &= again == Some(NoCapability) && untouched && next.is_none() && answers[0] == 14;

    // The largest message, and one more of each (FS-25).
    let calling = |length: u64, handles: &[u64]| {
        let send = Message { bytes: AREA, length, capabilities: handles.as_ptr() as u64, capability_count: handles.len() as u64 };
        unit::call(e, &mut call_with(send, NOWHERE)).err()
    };
    let eight = [area; 8];
    let mut call =
        call_with(Message { bytes: AREA, length: 4096, capabilities: eight.as_ptr() as u64, capability_count: 8 }, NOWHERE);
    set(0, CALL, e, &raw mut call as u64);
    let mut handles = [0u64; 8];
    let mut receive = receive_with(Buffer {
        bytes: AREA + 2 * abi::PAGE,
        most_bytes: 4096,
        capabilities: handles.as_mut_ptr() as u64,
        most_capabilities: 8,
    });
    let largest = unit::receive(e, &mut receive).and(unit::reply(receive.reply, &NOTHING));
    let whole = receive.length == 4096
        && receive.capability_count == 8
        && handles.iter().all(|&handle| unit::drop_capability(handle).is_ok());
    let delivered = result(0);
    let (bytes, count) = (calling(4097, &[]), calling(0, &[area; 9]));
    println!(
        "smoke: 4,096 bytes with 8 capabilities: {largest:?} and {delivered:?}, whole: {whole}; 4,097 bytes: {bytes:?}; 9 capabilities: {count:?}"
    );
    all &= largest.is_ok() && delivered.is_none() && whole && bytes == Some(TooLarge) && count == Some(TooLarge);

    // From here on, whatever is done leaves the unit holding what it holds now.
    let before = (held(&mut ids), free_slot());

    // A waiting receiver takes no more than it asked for (FS-57), and waits on.
    let mut plain = [call_with(NOTHING, NOWHERE); 2];
    let mut small = receive_with(Buffer { bytes: AREA + 2 * abi::PAGE, most_bytes: 64, ..NOWHERE });
    set(1, RECEIVE, e, &raw mut small as u64);
    pause();
    let (bytes, count) = (calling(65, &[]), calling(0, &[area]));
    let unchanged = (held(&mut ids), free_slot()) == before;
    let mut fits = call_with(Message { bytes: AREA, length: 64, ..NOTHING }, NOWHERE);
    set(0, CALL, e, &raw mut fits as u64);
    let took = result(1);
    let _ = unit::reply(small.reply, &NOTHING);
    let fitted = result(0);
    println!(
        "smoke: a receiver taking 64 bytes and no capability: 65 bytes {bytes:?}, a capability {count:?}, its table unchanged: {unchanged}; then 64 bytes: {took:?} and {fitted:?}, {} received",
        small.length
    );
    all &= bytes == Some(TooLarge) && count == Some(TooLarge) && unchanged && took.is_none() && fitted.is_none() && small.length == 64;

    // A receiver that ends (FS-27): the call it had received, the call waiting, a new call.
    let mut pass = [Pass { handle: first::CONSOLE, rights: right::WRITE }; 13];
    pass[0] = Pass { handle: e, rights: right::CALL };
    pass[1] = Pass { handle: abi::ITSELF, rights: right::READ | right::CREATE };
    let server = create(&pass).unwrap();
    let mut theirs = [0u64; 1];
    let mut receive = receive_with(Buffer { capabilities: theirs.as_mut_ptr() as u64, most_capabilities: 1, ..NOWHERE });
    let _ = unit::receive(e, &mut receive).and(unit::reply(receive.reply, &NOTHING));
    for who in 0..2 {
        set(who, CALL, theirs[0], &raw mut plain[who] as u64);
        pause();
    }
    // The server has received one of the two when its second call arrives.
    let _ = unit::receive(e, &mut receive);
    let told = receive.reply;
    let ended = unit::end(server);
    let (received, waiting) = (result(0), result(1));
    let new = unit::call(theirs[0], &mut plain[0]).err();
    let late = unit::reply(told, &NOTHING).err();
    let _ = (unit::drop_capability(told), unit::drop_capability(theirs[0]), unit::drop_capability(server));
    println!(
        "smoke: a receiver ended ({ended:?}): the call it had received {received:?}, the call waiting {waiting:?}, a new call {new:?}; a reply to a caller that ended: {late:?}"
    );
    all &= [received, waiting, new, late] == [Some(Ended); 4];

    // A reply handle dropped, and an endpoint destroyed under a waiting call.
    set(0, CALL, e, &raw mut plain[0] as u64);
    let mut receive = receive_with(NOWHERE);
    let dropped = unit::receive(e, &mut receive).and(unit::drop_capability(receive.reply));
    let unanswered = result(0);
    let short = unit::create_endpoint(first::SELF).unwrap();
    set(0, CALL, short, &raw mut plain[0] as u64);
    pause();
    let destroyed = unit::drop_capability(short);
    let waiting = result(0);
    println!(
        "smoke: a reply handle dropped ({dropped:?}): its call returns {unanswered:?}; an endpoint dropped ({destroyed:?}) under a waiting call: {waiting:?}"
    );
    all &= dropped.is_ok() && unanswered == Some(Ended) && waiting == Some(Ended);

    // A reply larger than the caller's reply buffer is the replier's to shorten.
    let mut answer = [0u8; 4];
    let mut call = call_with(NOTHING, Buffer { bytes: answer.as_mut_ptr() as u64, most_bytes: 4, ..NOWHERE });
    set(0, CALL, e, &raw mut call as u64);
    let _ = unit::receive(e, &mut receive);
    let longer = unit::reply(receive.reply, &Message { bytes: AREA, length: 5, ..NOTHING }).err();
    pause();
    let waits = !returned(0);
    let fitting = unit::reply(receive.reply, &Message { bytes: AREA, length: 4, ..NOTHING });
    let fitted = result(0);
    println!(
        "smoke: a reply of 5 bytes to a caller taking 4: {longer:?}, the caller waiting on: {waits}; then 4 on the same handle: {fitting:?}, the call {fitted:?} with {} bytes",
        call.reply_length
    );
    all &= longer == Some(TooLarge) && waits && fitting.is_ok() && fitted.is_none() && call.reply_length == 4;

    // A caller whose call is unmapped while it waits, and one whose reply buffer is read-only.
    // SAFETY: HOLE is a page mapped to write.
    unsafe { write_volatile(HOLE as *mut Call, plain[0]) };
    set(0, CALL, e, HOLE);
    pause();
    let _ = unit::unmap(hole, HOLE);
    let mut beside = receive_with(NOWHERE);
    set(1, RECEIVE, e, &raw mut beside as u64);
    let gone = result(0);
    set(0, CALL, e, &raw mut plain[0] as u64);
    let next = result(1).or(unit::reply(beside.reply, &NOTHING).err()).or(result(0));
    unit::map(hole, HOLE, RW).unwrap();
    put(HOLE, 0);
    let mut call = call_with(NOTHING, Buffer { bytes: READS, most_bytes: 8, ..NOWHERE });
    set(0, CALL, e, &raw mut call as u64);
    let _ = unit::receive(e, &mut receive);
    put(AREA, 0x77);
    let replied = unit::reply(receive.reply, &Message { bytes: AREA, length: 1, ..NOTHING });
    let unwritable = result(0);
    let spent = unit::reply(receive.reply, &NOTHING).err();
    println!(
        "smoke: a call unmapped before it is received: {gone:?}, the receiver going on to the next: {next:?}; a reply buffer that is read-only: reply {replied:?}, the call {unwritable:?}, the handle then {spent:?}"
    );
    all &= gone == Some(BadArgument) && next.is_none() && replied.is_ok() && unwritable == Some(BadArgument) && spent == Some(NoCapability);

    // A receiver whose argument is unmapped while it waits, and one whose buffer is read-only:
    // each is refused when a call comes, and the call waits for the next receiver.
    let mut refused = [None; 2];
    let mut went_on = true;
    for (index, at) in [HOLE, &raw mut beside as u64].into_iter().enumerate() {
        // SAFETY: both are writable and hold a `Receive`.
        unsafe { write_volatile(at as *mut Receive, receive_with(Buffer { bytes: READS, most_bytes: 8, ..NOWHERE })) };
        set(1, RECEIVE, e, at);
        pause();
        if index == 0 {
            let _ = unit::unmap(hole, HOLE);
        }
        let mut call = call_with(Message { bytes: AREA, length: 1, ..NOTHING }, NOWHERE);
        set(0, CALL, e, &raw mut call as u64);
        refused[index] = result(1);
        went_on &= serve(e) && result(0).is_none();
    }
    println!(
        "smoke: a receiver unmapped while it waits: {:?}; one whose buffer is read-only: {:?}; each call served by the next receiver: {went_on}, the page reads {}",
        refused[0],
        refused[1],
        byte(READS)
    );
    all &= refused == [Some(BadArgument); 2] && went_on && byte(READS) == 0;
    unit::map(hole, HOLE, RW).unwrap();

    // Two threads receiving on one endpoint each get a call of their own.
    let mut two = [receive_with(NOWHERE); 2];
    for who in 0..2 {
        set(who, RECEIVE, e, &raw mut two[who] as u64);
        pause();
    }
    let callers = [0, 1].map(|_| create(&[Pass { handle: e, rights: right::CALL }; 9]).unwrap());
    let both = [result(0), result(1)];
    let apart = two[0].stamp.unit > 1 && two[1].stamp.unit > 1 && two[0].stamp.unit != two[1].stamp.unit;
    let replied = two.iter().all(|receive| unit::reply(receive.reply, &NOTHING).is_ok());
    for unit in callers {
        let _ = (unit::end(unit), unit::drop_capability(unit));
    }
    println!("smoke: two threads receiving on one endpoint: {both:?}, each a call of its own: {apart}, both replied to: {replied}");
    all &= both == [None; 2] && apart && replied;

    // A receiver that faults (FS-27): the call it had received returns at the fault, while
    // the unit is kept as faulted.
    let told = unit::create_endpoint(first::SELF).unwrap();
    let mut pass = [Pass { handle: first::CONSOLE, rights: right::WRITE }; 14];
    pass[0] = Pass { handle: e, rights: right::CALL };
    pass[1] = Pass { handle: abi::ITSELF, rights: right::READ | right::CREATE };
    let faulter = create_told(&pass, 1 << 20, told).unwrap();
    let mut receive = receive_with(Buffer { capabilities: theirs.as_mut_ptr() as u64, most_capabilities: 1, ..NOWHERE });
    let _ = unit::receive(e, &mut receive).and(unit::reply(receive.reply, &NOTHING));
    set(0, CALL, theirs[0], &raw mut plain[0] as u64);
    let (fault, _, _) = receive_fault(told, 24);
    let unanswered = result(0);
    let kept = unit::read_unit(faulter, &mut ids).map(|facts| facts.state) == Ok(abi::state::FAULTED);
    let _ = (unit::end(faulter), unit::drop_capability(faulter), unit::drop_capability(theirs[0]), unit::drop_capability(told));
    println!("smoke: a receiver that faults ({fault:?}): the call it had received returns {unanswered:?}, the unit kept as faulted: {kept}");
    all &= fault.is_ok() && unanswered == Some(Ended) && kept;

    // An endpoint lives while a capability can receive from it (FS-27), wherever that one
    // is: here the one derived for it is moved in a call, serves a call, and is dropped.
    let gone = unit::create_endpoint(first::SELF).unwrap();
    let callable = unit::derive(gone, right::CALL).unwrap();
    let named = [unit::derive(gone, right::RECEIVE).unwrap() | abi::MOVE];
    let first_dropped = unit::drop_capability(gone);
    let mut call = call_with(Message { capabilities: named.as_ptr() as u64, capability_count: 1, ..NOTHING }, NOWHERE);
    set(0, CALL, e, &raw mut call as u64);
    let moved = unit::receive(e, &mut receive).and(unit::reply(receive.reply, &NOTHING)).err().or(result(0));
    set(0, CALL, callable, &raw mut plain[0] as u64);
    let alive = serve(theirs[0]) && result(0).is_none();
    set(0, CALL, callable, &raw mut plain[0] as u64);
    pause();
    let last = unit::drop_capability(theirs[0]);
    let waiting = result(0);
    let new = unit::call(callable, &mut plain[1]).err();
    let _ = unit::drop_capability(callable);
    // A unit whose fault endpoint went that way is ended when it faults.
    let (lost, go) = (unit::create_endpoint(first::SELF).unwrap(), unit::create_endpoint(first::SELF).unwrap());
    let tells = unit::derive(lost, right::CALL).unwrap();
    let mut pass = [Pass { handle: first::CONSOLE, rights: right::WRITE }; 12];
    pass[0] = Pass { handle: go, rights: right::CALL };
    let orphan = create_told(&pass, 1 << 20, tells).unwrap();
    let (_, start, _) = receive_fault(go, 0);
    let _ = (unit::drop_capability(lost), unit::reply(start.reply, &NOTHING));
    let orphaned = settled(orphan).err();
    let _ = (unit::drop_capability(orphan), unit::drop_capability(tells), unit::drop_capability(go));
    println!(
        "smoke: an endpoint whose first capability is dropped ({first_dropped:?}), its one to receive moved ({moved:?}): serves a call: {alive}; that one dropped ({last:?}): the call waiting {waiting:?}, a new call {new:?}; a unit faulting with such a fault endpoint: {orphaned:?}"
    );
    all &= moved.is_none() && alive && waiting == Some(Ended) && new == Some(Ended) && orphaned == Some(Ended);

    // 10,000 calls, each with a capability: copied and one copied back in the reply, moved,
    // refused by a receiver that takes none, and received but left unanswered.
    let mut passed = unit::derive(area, right::READ).unwrap();
    let mut as_expected = 0;
    for round in 0..10_000u64 {
        let way = round % 4;
        let named = [if way == 1 { passed | abi::MOVE } else { passed }];
        let (mut back, mut got) = ([0u64; 1], [0u64; 1]);
        let mut call = call_with(
            Message { capabilities: named.as_ptr() as u64, capability_count: 1, ..NOTHING },
            Buffer { capabilities: back.as_mut_ptr() as u64, most_capabilities: 1, ..NOWHERE },
        );
        let mut receive =
            receive_with(Buffer { capabilities: got.as_mut_ptr() as u64, most_capabilities: u64::from(way != 2), ..NOWHERE });
        let good = if way == 2 {
            set(1, RECEIVE, e, &raw mut receive as u64);
            let refused = unit::call(e, &mut call).err();
            set(0, CALL, e, &raw mut plain[0] as u64);
            let took = result(1);
            refused == Some(TooLarge) && took.is_none() && unit::reply(receive.reply, &NOTHING).is_ok() && result(0).is_none()
        } else {
            set(0, CALL, e, &raw mut call as u64);
            let received = unit::receive(e, &mut receive).is_ok() && receive.capability_count == 1;
            let answered = match way {
                0 => {
                    let copy = Message { capabilities: got.as_ptr() as u64, capability_count: 1, ..NOTHING };
                    unit::reply(receive.reply, &copy).and(unit::drop_capability(got[0]))
                }
                1 => {
                    passed = got[0];
                    unit::reply(receive.reply, &NOTHING)
                }
                _ => unit::drop_capability(got[0]).and(unit::drop_capability(receive.reply)),
            };
            let returned = result(0);
            received
                && answered.is_ok()
                && match way {
                    0 => returned.is_none() && call.reply_capability_count == 1 && unit::drop_capability(back[0]).is_ok(),
                    1 => returned.is_none(),
                    _ => returned == Some(Ended),
                }
        };
        as_expected += u64::from(good);
    }
    let _ = unit::drop_capability(passed);
    let after = (held(&mut ids), free_slot());
    println!(
        "smoke: 10,000 calls with a capability copied, moved, refused and left unanswered: {as_expected} as expected; held and the table as before: {}",
        after == before
    );
    all &= as_expected == 10_000 && after == before;
    let _ = unit::drop_capability(e);
    println!("smoke: area 1.4: every check as expected: {all}");
}

/// Area 1.5's units, by the number of capabilities each is passed: one that spins, one that
/// creates and ends spinning units, and five that take what they can of one thing.
const SPINNER: u64 = 15;
const CHURNER: u64 = 16;
const TAKER: u64 = 17;
const LAST_TAKER: u64 = TAKER + 4;
const TAKEN: [&str; 5] = ["memory objects of 1 MiB", "endpoints", "capabilities", "threads", "mappings 512 GiB apart"];
const MIB: u64 = 1 << 20;

// A thread that uses no stack: it gives the processor up, for ever.
core::arch::global_asm!(".global smoke_idler", "smoke_idler:", "mov eax, 1", "syscall", "jmp smoke_idler");

unsafe extern "C" {
    safe fn smoke_idler() -> !;
}

/// The processor's clock, which a unit may read too.
fn clock() -> u64 {
    let (low, high): (u32, u32);
    // SAFETY: `rdtsc` reads a counter into the two registers and has no other effect.
    unsafe { core::arch::asm!("rdtsc", out("eax") low, out("edx") high, options(nomem, nostack, preserves_flags)) };
    (high as u64) << 32 | low as u64
}

/// A unit that creates a spinning unit with a share of 50 and ends it, for ever (FS-36). Its
/// handle 0 is itself, its handle 1 the image.
fn churner() {
    let pass = [Pass { handle: 1, rights: right::READ }; SPINNER as usize];
    loop {
        if let Ok(unit) = create_as(1, &pass, MIB, 50, abi::NO_HANDLE) {
            for _ in 0..20 {
                unit::yield_now();
            }
            let _ = (unit::end(unit), unit::drop_capability(unit));
        }
    }
}

/// A unit that takes one kind of thing until it is refused (FS-29, FS-30), and tells its
/// creator in a call on its handle 1: the refusal, how many it took, and what it held before
/// and after the call that was refused. Its handle 0 is itself.
fn taker(what: u64) {
    let held = || unit::read_unit(0, &mut []).map_or(0, |facts| facts.held);
    let page = unit::create_memory(0, 1);
    let mut count = 0u64;
    let (refusal, before) = loop {
        // What a mapping is made through is taken first: the call to be refused is the map.
        let through = if what == 4 { page.and_then(|page| unit::derive(page, right::READ | right::MAP)) } else { Ok(0) };
        let before = held();
        let result = match what {
            0 => unit::create_memory(0, 256).map(|_| ()),
            1 => unit::create_endpoint(0).map(|_| ()),
            2 => unit::derive(0, right::READ).map(|_| ()),
            3 => unit::start_thread(0, smoke_idler, abi::STACK_TOP),
            _ => through.and_then(|handle| unit::map(handle, (count + 1) << 39, right::READ)),
        };
        match result {
            Ok(()) => count += 1,
            Err(refusal) => break (refusal, before),
        }
    };
    let report = [refusal as u64, count, before, held()];
    let message = Message { bytes: report.as_ptr() as u64, length: 32, capabilities: 0, capability_count: 0 };
    let _ = unit::call(1, &mut call_with(message, NOWHERE));
    loop {
        unit::yield_now();
    }
}

/// Asks a kernel with test seams how many pages are in use that no unit is charged for
/// (FS-30), through a handle for a unit that may be ended. True when it says none, or is a
/// kernel that has no seam to ask.
fn charged(unit: u64, asked: &mut u64) -> bool {
    match unit::test_seam_value(unit, abi::seam::UNCHARGED_PAGES) {
        Ok(pages) => {
            *asked += 1;
            if pages != 0 {
                println!("smoke: {pages} page(s) in use that no unit is charged for, or charged and not in use");
            }
            pages == 0
        }
        Err(refusal) => refusal == abi::Refusal::BadArgument,
    }
}

/// Spins for `cycles` of the processor's clock, reading it all the while: the cycles this
/// thread ran by its own measure, how often it was away (two readings more than a microsecond
/// or so apart), for how many cycles in all, and the longest of them.
fn ran(cycles: u64) -> (u64, u64, u64, u64) {
    let (mut ran, mut times, mut away, mut longest) = (0, 0, 0, 0);
    let from = clock();
    let mut last = from;
    while last - from < cycles {
        let now = clock();
        if now - last < 3000 {
            ran += now - last;
        } else {
            times += 1;
            away += now - last;
            longest = longest.max(now - last);
        }
        last = now;
    }
    (ran, times, away, longest)
}

/// What the kernel charged this unit while it spun for `cycles`, against what it ran by its
/// own measure (FS-33): said, not judged.
fn charged_and_ran(what: &str, rate: (u64, u64), cycles: u64) {
    let used = || unit::read_unit(first::SELF, &mut []).map_or(0, |facts| facts.used_nanoseconds);
    let before = used();
    let (ran, times, away, longest) = ran(cycles);
    let charged = (u128::from(used() - before) * u128::from(rate.0) / u128::from(rate.1)) as u64;
    println!(
        "smoke: {what}: charged {charged} cycles, ran {ran} by its own measure ({} per mille); away {times} times for {away} cycles, the longest {longest}",
        u128::from(ran) * 1000 / u128::from(charged.max(1))
    );
}

/// A second thread of the first unit, which counts while it is told to and then only gives
/// the processor up. It goes round as the first thread does in `shares`, by `turn`, so that
/// what the two count in one second can be held against each other.
static SPIN: AtomicU64 = AtomicU64::new(1);
static SPUN: AtomicU64 = AtomicU64::new(0);
static ROUNDS: AtomicU64 = AtomicU64::new(0);

/// Once round: counts, and reads the clock and whether to go on.
#[inline(always)]
fn turn(count: &AtomicU64) -> (u64, bool) {
    count.fetch_add(1, Relaxed);
    (clock(), SPIN.load(Relaxed) == 1)
}

extern "C" fn spins() -> ! {
    while turn(&SPUN).1 {}
    loop {
        unit::yield_now();
    }
}

/// What each of `units` used of one second, in hundredths of a percent, and how often this
/// thread went round while it waited for the second to pass. The second is this
/// unit's own, by the processor's clock, of which `rate` says how many cycles went by in how
/// many nanoseconds of this unit's use while it had the whole processor.
fn shares(rate: (u64, u64), units: &[u64], percent: &mut [u64]) -> u64 {
    let used = |handle: u64| unit::read_unit(handle, &mut []).map_or(0, |facts| facts.used_nanoseconds);
    let second = (u128::from(rate.0) * 1_000_000_000 / u128::from(rate.1)) as u64;
    let mut start = [0u64; 4];
    for (start, &unit) in start.iter_mut().zip(units) {
        *start = used(unit);
    }
    let from = clock();
    let rounds = ROUNDS.load(Relaxed);
    while turn(&ROUNDS).0 - from < second {}
    let rounds = ROUNDS.load(Relaxed) - rounds;
    for ((percent, start), &unit) in percent.iter_mut().zip(start).zip(units) {
        *percent = used(unit) - start;
    }
    let cycles = clock() - from;
    for percent in percent.iter_mut() {
        *percent = (u128::from(*percent) * u128::from(rate.0) * 10_000 / (u128::from(rate.1) * u128::from(cycles))) as u64;
    }
    rounds
}

/// Area 1.5: memory within the quota and the kernel's part in it (FS-29, FS-30), quota and
/// share out of the creator's and back (FS-31, FS-32, FS-36), use by the processor's clock
/// (FS-33), and shares as limits and as guarantees (FS-34 to FS-36).
fn quotas() {
    use abi::Refusal::OverQuota;
    let facts = |handle: u64| unit::read_unit(handle, &mut []).unwrap();
    let within = |percent: u64, share: u64| (share * 100 - 200..=share * 100 + 200).contains(&percent);
    let mut asked = 0;
    let mut all = true;

    // Room in the table for what follows, so that what this unit holds changes by nothing
    // but what is looked at.
    let room = [(); 4].map(|()| unit::derive(first::SELF, 0).unwrap());
    for handle in room {
        let _ = unit::drop_capability(handle);
    }
    let report = unit::create_endpoint(first::SELF).unwrap();
    let start = facts(first::SELF);
    let left = start.quota - start.given - start.held;

    // Quota comes out of the creator's, and a unit that asks for more than is left changes
    // nothing (FS-31); a full account refuses, whatever is taken (FS-29, FS-30).
    let too_much = create_as(first::IMAGE, &MANY[..SPINNER as usize], left + abi::PAGE, 10, abi::NO_HANDLE).err();
    let after = facts(first::SELF);
    let unchanged = (after.given, after.held, after.share) == (start.given, start.held, start.share);
    println!("smoke: a unit of one page more than the {} MiB left: {too_much:?}, the account unchanged: {unchanged}", left >> 20);
    all &= too_much == Some(OverQuota) && unchanged;
    for what in 0..=LAST_TAKER - TAKER {
        let quota = if what == 0 { 16 * MIB } else { MIB };
        let mut pass = [Pass { handle: first::CONSOLE, rights: right::WRITE }; LAST_TAKER as usize];
        pass[0] = Pass { handle: abi::ITSELF, rights: right::READ | right::CREATE };
        pass[1] = Pass { handle: report, rights: right::CALL };
        let taker = create_as(first::IMAGE, &pass[..(TAKER + what) as usize], quota, 10, abi::NO_HANDLE).unwrap();
        let given = facts(first::SELF).given - start.given;
        let mut said = [0u64; 4];
        let mut receive = receive_with(Buffer { bytes: said.as_mut_ptr() as u64, most_bytes: 32, ..NOWHERE });
        let received = unit::receive(report, &mut receive);
        let [refusal, count, before, held] = said;
        let read = facts(taker);
        let exact = charged(taker, &mut asked);
        let enough = match what {
            0 => count >= 14 && read.held > quota - 260 * abi::PAGE,
            // A table has 1,024 slots, and the unit started with some in use.
            2 => (900..1024).contains(&count),
            _ => count >= 32,
        };
        println!(
            "smoke: a unit of {} MiB taking {}: {:?} after {count}, holding {} KiB before the refusal and {} KiB after, {} KiB read; {} KiB given by its creator",
            quota >> 20,
            TAKEN[what as usize],
            abi::Refusal::from_status(refusal),
            before >> 10,
            held >> 10,
            read.held >> 10,
            given >> 10
        );
        all &= received.is_ok() && refusal == OverQuota as u64 && before == held && read.held == held && held <= quota;
        all &= enough && exact && given == quota && read.quota == quota && read.given == 0;
        let _ = (unit::reply(receive.reply, &NOTHING), unit::end(taker), unit::drop_capability(taker));
        // An ended unit's quota returns (FS-32), and nothing of it stays with its creator.
        let after = facts(first::SELF);
        all &= (after.given, after.held) == (start.given, start.held);
    }

    // A unit whose fault endpoint is destroyed keeps no page of it: its creator is charged
    // for the endpoint no longer, and no one else is to be.
    let told = unit::create_endpoint(first::SELF).unwrap();
    let watched = create_told(&MANY[..SPINNER as usize], MIB, told).unwrap();
    let dropped = unit::drop_capability(told);
    let exact = charged(watched, &mut asked);
    let held = facts(first::SELF).held;
    println!("smoke: a fault endpoint dropped ({dropped:?}) while its unit runs: no page left uncharged: {exact}, its creator holds as before: {}", held == start.held);
    all &= exact && held == start.held;
    let _ = (unit::end(watched), unit::drop_capability(watched));

    // Shares come out of the creator's, and a share it has not got is refused (FS-36).
    let first_child = create_as(first::IMAGE, &MANY[..SPINNER as usize], MIB, 40, abi::NO_HANDLE).unwrap();
    let second_child = create_as(first::IMAGE, &MANY[..SPINNER as usize], MIB, 50, abi::NO_HANDLE).unwrap();
    let before = facts(first::SELF);
    let third = create_as(first::IMAGE, &MANY[..SPINNER as usize], MIB, 20, abi::NO_HANDLE).err();
    let after = facts(first::SELF);
    let unchanged = (after.given, after.held, after.share) == (before.given, before.held, before.share);
    let _ = (unit::end(first_child), unit::drop_capability(first_child));
    let _ = (unit::end(second_child), unit::drop_capability(second_child));
    let back = facts(first::SELF);
    println!(
        "smoke: shares of 40 and 50 given leave {}; 20 more: {third:?}, the account unchanged: {unchanged}; both ended leave {}",
        before.share, back.share
    );
    all &= before.share == 10 && third == Some(OverQuota) && unchanged && back.share == 100 && back.given == start.given;
    println!("smoke: area 1.5: accounts: every check as expected: {all}; the kernel was asked {asked} time(s) for pages no unit is charged for");

    // Time by the processor's clock, not by ticks (FS-33): two readings one after the other
    // differ, and by far less than a tick. Then what the clock counts in 100 ms of this
    // unit's use while it has the whole processor, which makes the clock this unit's own.
    let used = || facts(first::SELF).used_nanoseconds;
    let (one, two) = (used(), used());
    let (from, start_used) = (clock(), used());
    while used() - start_used < 100_000_000 {}
    let rate = (clock() - from, used() - start_used);
    let fine = one < two && two - one < 500_000;
    println!(
        "smoke: two readings of this unit's use are {} ns apart; the clock counts {} MHz by the kernel's time",
        two - one,
        u128::from(rate.0) * 1000 / u128::from(rate.1)
    );
    // How long the kernel is away in one call: no other unit runs meanwhile (FS-56).
    let before = used();
    let made = create_as(first::IMAGE, &MANY[..SPINNER as usize], 16 * MIB, 10, abi::NO_HANDLE).unwrap();
    let created = used();
    let _ = unit::end(made);
    let ended = used();
    let _ = unit::drop_capability(made);
    println!("smoke: create-unit took {} us of this unit's time, and its end {} us", (created - before) / 1000, (ended - created) / 1000);
    // What the kernel's own work costs a unit: a system call that does nothing, there and
    // back, and what a unit is charged beside what it runs.
    let from = clock();
    for _ in 0..10_000 {
        let _ = unit::raw(77, 0, 0, 0, 0, 0, 0);
    }
    println!("smoke: a system call that is refused at once takes {} cycles, there and back", (clock() - from) / 10_000);
    let fifth = (u128::from(rate.0) * 200_000_000 / u128::from(rate.1)) as u64;
    charged_and_ran("a unit with the whole processor, for 200 ms", rate, fifth);
    let mut all = fine;
    let mut percent = [0u64; 4];
    let spinner = |share: u64| create_as(first::IMAGE, &MANY[..SPINNER as usize], MIB, share, abi::NO_HANDLE).unwrap();
    let show = |percent: u64| (percent / 100, percent % 100);

    // A share is a limit on an idle processor (FS-34): 80 of 100 are with a unit that waits.
    let nowhere = unit::create_endpoint(first::SELF).unwrap();
    let mut pass = [Pass { handle: first::CONSOLE, rights: right::WRITE }; 9];
    pass[0] = Pass { handle: nowhere, rights: right::CALL };
    let waits = create_as(first::IMAGE, &pass, MIB, 80, abi::NO_HANDLE).unwrap();
    let a = spinner(10);
    charged_and_ran("a unit with a share of 10 beside another, the processor idle for the rest, for 1 s", rate, 5 * fifth);
    // This unit spins on two threads meanwhile: its share is the unit's, and each thread
    // has its turn of it, however small the share.
    const SPINS: u64 = 0x5600_0000;
    let stack = unit::create_memory(first::SELF, 2).unwrap();
    unit::map(stack, SPINS, right::READ | right::WRITE).unwrap();
    unit::start_thread(first::SELF, spins, SPINS + 2 * abi::PAGE).unwrap();
    // The other thread's count over the same second as this one's: both are read as this
    // thread comes out of its second.
    let before = SPUN.load(Relaxed);
    let rounds = shares(rate, &[a, first::SELF], &mut percent);
    let spun = SPUN.load(Relaxed) - before;
    SPIN.store(0, Relaxed);
    let held = within(percent[0], 10) && within(percent[1], 10);
    println!(
        "smoke: shares of 10 and 10 on a processor idle for the rest: {}.{:02} and {}.{:02} percent of a second, within 2 points: {held}",
        show(percent[0]).0, show(percent[0]).1, show(percent[1]).0, show(percent[1]).1
    );
    all &= held;
    let _ = (unit::end(waits), unit::drop_capability(waits), unit::drop_capability(nowhere));

    // Each unit its share and no more, when all of them spin (FS-34, FS-35).
    let (b, c) = (spinner(30), spinner(50));
    for round in 0..2 {
        let alone = shares(rate, &[a, b, c, first::SELF], &mut percent);
        if round == 0 {
            // The two threads against each other, over the one second both went round in: a
            // host that stalls takes from both. What one thread goes alone, in another
            // second, is said and not judged.
            let halved = (30..=70).contains(&(rounds * 100 / (rounds + spun).max(1)));
            println!(
                "smoke: one of this unit's two threads went round {rounds} times in its second, the other {spun} times in the same: each had its half: {halved}; alone, in a later second, {alone} times"
            );
            all &= halved;
        }
        let held = within(percent[0], 10) && within(percent[1], 30) && within(percent[2], 50) && within(percent[3], 10);
        println!(
            "smoke: shares of 10, 30, 50 and 10, all spinning: {}.{:02}, {}.{:02}, {}.{:02} and {}.{:02} percent of a second, within 2 points: {held}",
            show(percent[0]).0, show(percent[0]).1, show(percent[1]).0, show(percent[1]).1,
            show(percent[2]).0, show(percent[2]).1, show(percent[3]).0, show(percent[3]).1
        );
        all &= held;
    }
    for unit in [a, b, c] {
        let _ = (unit::end(unit), unit::drop_capability(unit));
    }

    // A unit with a share of 60 that creates spinning units with 50 of it and ends them, in
    // a loop, takes nothing from the others (FS-35, FS-36); and the accounts stay exact.
    let a = spinner(30);
    let mut pass = [Pass { handle: first::IMAGE, rights: right::READ }; CHURNER as usize];
    pass[0] = Pass { handle: abi::ITSELF, rights: right::READ | right::CREATE };
    let d = create_as(first::IMAGE, &pass, 8 * MIB, 60, abi::NO_HANDLE).unwrap();
    let mut exact = true;
    for _ in 0..2 {
        shares(rate, &[a, first::SELF], &mut percent);
        exact &= charged(d, &mut asked);
        let held = within(percent[0], 30) && percent[1] >= 800;
        println!(
            "smoke: shares of 30 and 10 beside a unit of 60 creating and ending units of 50: {}.{:02} and {}.{:02} percent of a second, within 2 points: {held}",
            show(percent[0]).0, show(percent[0]).1, show(percent[1]).0, show(percent[1]).1
        );
        all &= held;
    }
    // Ids are counted up and never used again (FS-39): a unit made now says how many were
    // made since `d`. It is given no share, and never runs.
    let last = create_as(first::IMAGE, &MANY[..SPINNER as usize], MIB, 0, abi::NO_HANDLE).unwrap();
    let made = facts(last).id - facts(d).id - 1;
    let churned = made >= 4;
    let _ = (unit::end(last), unit::drop_capability(last));
    for unit in [a, d] {
        let _ = (unit::end(unit), unit::drop_capability(unit));
    }
    let _ = unit::drop_capability(report);
    let back = facts(first::SELF);
    let returned = back.share == 100 && back.given == start.given;
    println!("smoke: {made} units were created and ended meanwhile, no page left uncharged: {exact}; quota and share back: {returned}");
    // With the whole processor again, and the other thread only giving it up: each `yield` of this one is a switch
    // to it and one back. The quickest of 100 rounds of 100, so that no tick is in it.
    let mut quickest = u64::MAX;
    for _ in 0..100 {
        let from = clock();
        for _ in 0..100 {
            unit::yield_now();
        }
        quickest = quickest.min((clock() - from) / 100);
    }
    println!("smoke: a yield to another thread of the unit and back takes {quickest} cycles: two system calls and two switches");
    println!("smoke: area 1.5: accounts while units come and go: as expected: {}", churned && exact && returned);
    println!("smoke: area 1.5: time: every share within 2 points: {all}");
}

// Two faults at addresses the first unit knows: an instruction a unit may not execute, and a
// division by zero.
core::arch::global_asm!(
    ".global smoke_privileged",
    "smoke_privileged:",
    "hlt",
    ".global smoke_divide",
    "smoke_divide:",
    "xor edx, edx",
    "xor ecx, ecx",
    ".global smoke_divides",
    "smoke_divides:",
    "div ecx",
    "ud2",
);

unsafe extern "C" {
    fn smoke_privileged() -> !;
    fn smoke_divide() -> !;
    fn smoke_divides() -> !;
}

/// An address no unit maps, and one in the kernel's image.
const UNMAPPED: u64 = 0x6000_0000_1008;
const KERNEL: u64 = 0xFFFF_FFFF_8011_0000;
/// One in the kernel's map of physical memory: where the second MiB of memory is mapped.
const PHYSICAL: u64 = 0xFFFF_8000_0010_0000;

/// As many passes as a table has slots: more than a small unit's quota has room for.
static MANY: [Pass; 1024] = [Pass { handle: first::CONSOLE, rights: right::WRITE }; 1024];

/// Area 1.6's unit, by the number of capabilities it is passed: one that tells the first unit
/// its stamp and does what it is told in the reply, again and again.
const ACTOR: u64 = 22;
/// What an actor is told: to end; to call on a handle; to receive on a handle and reply, twice;
/// to drop a label through a handle; to create a unit; to tell its stamp again.
const ENDS: u64 = 0;
const CALLS: u64 = 1;
const SERVES: u64 = 2;
const DROPS: u64 = 3;
const CREATES: u64 = 4;
const STAMPS: u64 = 5;

/// What an actor tells: what the last thing it was told came to, and its own stamp as
/// `stamp` gives it, with its first four labels and the sum of them all.
#[repr(C)]
#[derive(Clone, Copy)]
struct Report {
    result: [u64; 8],
    unit: u64,
    lineage_length: u64,
    lineage: [u8; 16],
    labels: u64,
    first: [u64; 4],
    sum: u64,
}

fn status(result: Result<(), abi::Refusal>) -> u64 {
    result.err().map_or(0, |refusal| refusal as u64)
}

/// Its handle 0 is the endpoint it tells the first unit on; what the others are, the first
/// unit knows.
fn actor() {
    let mut result = [0u64; 8];
    loop {
        let mut labels = [0u64; 256];
        let own = unit::stamp_with(&mut labels).unwrap_or(Stamp::empty());
        let mut report = Report {
            result,
            unit: own.unit,
            lineage_length: own.lineage_length,
            lineage: [0; 16],
            labels: own.labels,
            first: [0; 4],
            sum: labels.iter().sum(),
        };
        report.lineage.copy_from_slice(&own.lineage[..16]);
        report.first.copy_from_slice(&labels[..4]);
        let mut told = [0u64; 3];
        let message = Message { bytes: &raw const report as u64, length: size_of::<Report>() as u64, ..NOTHING };
        if unit::call(0, &mut call_with(message, Buffer { bytes: told.as_mut_ptr() as u64, most_bytes: 24, ..NOWHERE })).is_err() {
            return;
        }
        result = [0; 8];
        let mut from = [0u64; 4];
        match told[0] {
            // A call of 16 bytes: its result, the reply's length, whether the reply buffer is
            // as it was, and the reply's stamp.
            CALLS => {
                let sent = [0x5Eu8; 16];
                let mut answer = [0xEEu8; 16];
                let message = Message { bytes: sent.as_ptr() as u64, length: 16, ..NOTHING };
                let mut call = call_with(message, Buffer { bytes: answer.as_mut_ptr() as u64, most_bytes: 16, ..NOWHERE });
                call.stamp = unit::asking(&mut from);
                result[0] = status(unit::call(told[1], &mut call));
                result[1] = call.reply_length;
                result[2] = u64::from(answer == [0xEE; 16]);
                result[3] = call.stamp.unit;
                result[4] = call.stamp.labels;
                result[5] = from[0];
            }
            // One call received, and replied to twice with 16 bytes: the three results, the
            // call's stamp and its length.
            SERVES => {
                let mut bytes = [0u8; 32];
                let mut receive = receive_with(Buffer { bytes: bytes.as_mut_ptr() as u64, most_bytes: 32, ..NOWHERE });
                receive.stamp = unit::asking(&mut from);
                result[0] = status(unit::receive(told[1], &mut receive));
                let answer = [0xA5u8; 16];
                let message = Message { bytes: answer.as_ptr() as u64, length: 16, ..NOTHING };
                result[1] = status(unit::reply(receive.reply, &message));
                result[2] = status(unit::reply(receive.reply, &message));
                result[3] = receive.stamp.unit;
                result[4] = receive.stamp.labels;
                result[5] = from[0];
                result[6] = receive.length;
            }
            DROPS => result[0] = status(unit::declassify(told[2], told[1])),
            CREATES => result[0] = status(creates(told[1])),
            STAMPS => {}
            _ => return,
        }
    }
}

/// An actor labelled 7 and cleared for 7 and 8, holding no `name-lineage`, creates an actor
/// from the image at its handle 4, naming a lineage identity (FS-40) and the labels and
/// clearance `which` says (FS-43). The new unit tells the first unit where its creator does.
fn creates(which: u64) -> Result<(), abi::Refusal> {
    let pass = [Pass { handle: 0, rights: right::CALL }; ACTOR as usize];
    let name = *b"job-9/n9/9";
    let (labels, clearance): (&[u64], &[u64]) = match which {
        0 => (&[7], &[7]),
        1 => (&[], &[7]),
        2 => (&[7], &[7, 9]),
        3 => (&[7, 8], &[7]),
        _ => (&[7], &[]),
    };
    unit::create_unit(&CreateUnit {
        image: 4,
        quota: MIB * 3 / 4,
        share: 1,
        lineage: name.as_ptr() as u64,
        lineage_length: name.len() as u64,
        name_lineage: abi::NO_HANDLE,
        labels: labels.as_ptr() as u64,
        label_count: labels.len() as u64,
        clearance: clearance.as_ptr() as u64,
        clearance_count: if which == 4 { abi::EVERY_LABEL } else { clearance.len() as u64 },
        fault: abi::NO_HANDLE,
        pass: pass.as_ptr() as u64,
        pass_count: ACTOR,
    })
    .map(|_| ())
}

/// The address and the count of a list of labels, as `create-unit` takes them.
fn list(labels: &[u64]) -> (u64, u64) {
    (labels.as_ptr() as u64, labels.len() as u64)
}

/// A lineage identity named with the first unit's authority to name one, and none named.
fn name(text: &[u8]) -> (u64, u64, u64) {
    (text.as_ptr() as u64, text.len() as u64, first::NAME_LINEAGE)
}

const UNNAMED: (u64, u64, u64) = (0, 0, abi::NO_HANDLE);

/// A unit of 2 MiB passed `count` capabilities, the first of them `first` and the rest the
/// console, with this lineage (address, length, handle), these labels and this clearance.
fn create_stamped(
    count: u64,
    first: &[Pass],
    lineage: (u64, u64, u64),
    labels: (u64, u64),
    clearance: (u64, u64),
    fault: u64,
) -> Result<u64, abi::Refusal> {
    let mut pass = [Pass { handle: first::CONSOLE, rights: right::WRITE }; ACTOR as usize];
    pass[..first.len()].copy_from_slice(first);
    unit::create_unit(&CreateUnit {
        image: first::IMAGE,
        quota: 2 * MIB,
        share: 10,
        lineage: lineage.0,
        lineage_length: lineage.1,
        name_lineage: lineage.2,
        labels: labels.0,
        label_count: labels.1,
        clearance: clearance.0,
        clearance_count: clearance.1,
        fault,
        pass: pass.as_ptr() as u64,
        pass_count: count,
    })
}

/// Drops every label the first unit holds, with its capability for every label (FS-44): how
/// many it held.
fn clean() -> u64 {
    let mut labels = [0u64; 256];
    let held = unit::stamp_with(&mut labels).map_or(0, |stamp| stamp.labels);
    for label in &labels[..held.min(256) as usize] {
        let _ = unit::declassify(first::DECLASSIFY, *label);
    }
    held
}

/// What the first unit received from an actor: the result, what the actor told, the stamp
/// the kernel put on it with the first four labels, how many labels the first unit held
/// after it (and then dropped), and the handle to reply through.
struct Heard {
    result: Result<(), abi::Refusal>,
    report: Report,
    stamp: Stamp,
    labels: [u64; 4],
    took: u64,
    reply: u64,
}

impl Heard {
    /// Whether it arrived, and the actor's results begin with these.
    fn says(&self, results: &[u64]) -> bool {
        self.result.is_ok() && self.report.result[..results.len()] == *results
    }

    /// Whether the stamp on it and the stamp the actor read of itself both carry this id,
    /// this lineage identity and these labels, and the first unit took the labels on (FS-42).
    fn from(&self, id: u64, lineage: &[u8], labels: &[u64]) -> bool {
        let (count, shown) = (labels.len() as u64, labels.len().min(4));
        let length = lineage.len().min(16);
        self.stamp.unit == id
            && self.stamp.lineage_length == lineage.len() as u64
            && self.stamp.lineage[..lineage.len()] == *lineage
            && self.stamp.labels == count
            && self.labels[..shown] == labels[..shown]
            && self.took == count
            && self.report.unit == id
            && self.report.lineage_length == lineage.len() as u64
            && self.report.lineage[..length] == lineage[..length]
            && self.report.labels == count
            && self.report.first[..shown] == labels[..shown]
            && self.report.sum == labels.iter().sum::<u64>()
    }
}

/// Receives what an actor tells, asking for its labels, and drops the labels that came with
/// it: the first unit holds none between two of these.
fn hear(endpoint: u64) -> Heard {
    let mut report = Report { result: [0; 8], unit: 0, lineage_length: 0, lineage: [0; 16], labels: 0, first: [0; 4], sum: 0 };
    let mut labels = [0u64; 4];
    let mut receive = receive_with(Buffer { bytes: &raw mut report as u64, most_bytes: size_of::<Report>() as u64, ..NOWHERE });
    receive.stamp = unit::asking(&mut labels);
    let result = unit::receive(endpoint, &mut receive);
    Heard { result, report, stamp: receive.stamp, labels, took: clean(), reply: receive.reply }
}

/// Tells an actor what to do next, in the reply to what it told.
fn tell(heard: &Heard, what: u64, first: u64, second: u64) -> bool {
    let told = [what, first, second];
    unit::reply(heard.reply, &Message { bytes: told.as_ptr() as u64, length: 24, ..NOTHING }).is_ok()
}

/// Tells an actor what to do and receives what it tells when it has.
fn ask(endpoint: u64, heard: &Heard, what: u64, first: u64, second: u64) -> Heard {
    tell(heard, what, first, second);
    hear(endpoint)
}

/// Waits until a unit has ended; false if it has not after a long while.
fn gone(handle: u64) -> bool {
    for _ in 0..200_000 {
        if unit::read_unit(handle, &mut []).err() == Some(abi::Refusal::Ended) {
            return true;
        }
        unit::yield_now();
    }
    false
}

/// A call of 16 bytes by the first unit itself, which holds no label.
fn call_plain(endpoint: u64) -> Result<(), abi::Refusal> {
    let (sent, mut answer) = ([0x11u8; 16], [0u8; 16]);
    let message = Message { bytes: sent.as_ptr() as u64, length: 16, ..NOTHING };
    unit::call(endpoint, &mut call_with(message, Buffer { bytes: answer.as_mut_ptr() as u64, most_bytes: 16, ..NOWHERE }))
}

/// Area 1.6, the stamp: labels and clearance at `create-unit` and what they cost (FS-43,
/// FS-62, FS-30); the stamp on a call, on a reply and from `stamp` (FS-37); who names a
/// lineage identity (FS-40); the check at the delivery of a call, a reply and a fault
/// message, and the labels that follow what was delivered (FS-41, FS-42); the capability to
/// drop a label (FS-44); and ids that are used once (FS-39).
fn stamps() {
    use abi::Refusal::{BadArgument, NoCapability, NoRight, NotCleared, OverQuota, TooLarge};
    let refused = |refusal: abi::Refusal| refusal as u64;
    let mut good = true;
    let mut check = |passed: bool| {
        good &= passed;
        passed
    };
    let mut ids = [0u64; 4];
    let held = |ids: &mut [u64; 4]| unit::read_unit(first::SELF, ids).unwrap().held;
    let facts = |handle: u64| unit::read_unit(handle, &mut []).unwrap();
    // The table has its pages for all that follows before the account is read: a table
    // gives no page up.
    let warm: [u64; 64] = core::array::from_fn(|_| unit::derive(first::SELF, 0).unwrap());
    for handle in warm {
        let _ = unit::drop_capability(handle);
    }
    let (before, table) = (held(&mut ids), free_slot());
    let calls = |handle: u64| Pass { handle, rights: right::CALL };
    let receives = |handle: u64| Pass { handle, rights: right::RECEIVE };
    let endpoints: [u64; 12] = core::array::from_fn(|_| unit::create_endpoint(first::SELF).unwrap());
    let [to_a, to_b, to_c, to_n, to_u, to_w, to_x, to_y, at_b, at_c, at_n, at_w] = endpoints;
    let many: [u64; 300] = core::array::from_fn(|index| index as u64 + 1);
    let none = list(&[]);
    let with_endpoints = held(&mut ids);

    // The first unit's own: no label, an identity of no length, a capability for every label.
    let own = unit::stamp().unwrap();
    println!(
        "smoke: the first unit's stamp: unit {}, a lineage identity of {} bytes, {} labels; it drops a label it does not hold: {:?}",
        own.unit,
        own.lineage_length,
        own.labels,
        unit::declassify(first::DECLASSIFY, 7)
    );
    check(own.unit == 1 && own.lineage_length == 0 && own.labels == 0);

    // What `create-unit` refuses of labels, a clearance and a lineage identity, each leaving
    // the creator's account as it was.
    let seven = [7u64];
    let sizes = (
        create_stamped(ACTOR, &[], UNNAMED, list(&many[..257]), (0, abi::EVERY_LABEL), abi::NO_HANDLE).err(),
        create_stamped(ACTOR, &[], UNNAMED, (many.as_ptr() as u64, 1025), (0, abi::EVERY_LABEL), abi::NO_HANDLE).err(),
        create_stamped(ACTOR, &[], UNNAMED, none, (many.as_ptr() as u64, 1025), abi::NO_HANDLE).err(),
    );
    let unread = (
        create_stamped(ACTOR, &[], UNNAMED, (UNMAPPED, 1), (0, abi::EVERY_LABEL), abi::NO_HANDLE).err(),
        create_stamped(ACTOR, &[], UNNAMED, none, (UNMAPPED, 1), abi::NO_HANDLE).err(),
    );
    let beyond = create_stamped(ACTOR, &[], UNNAMED, list(&seven), none, abi::NO_HANDLE).err();
    let lineage = (
        create_stamped(ACTOR, &[], (many.as_ptr() as u64, 65, first::NAME_LINEAGE), none, none, abi::NO_HANDLE).err(),
        create_stamped(ACTOR, &[], (many.as_ptr() as u64, 4, first::CONSOLE), none, none, abi::NO_HANDLE).err(),
        create_stamped(ACTOR, &[], (many.as_ptr() as u64, 4, 999), none, none, abi::NO_HANDLE).err(),
    );
    let as_before = held(&mut ids) == with_endpoints;
    println!(
        "smoke: create-unit with 257 labels {:?}, with 1,025 named {:?}, a clearance of 1,025 {:?}; labels not mapped {:?}, a clearance not mapped {:?}; a label beyond its clearance {:?}",
        sizes.0, sizes.1, sizes.2, unread.0, unread.1, beyond
    );
    println!(
        "smoke: create-unit naming a lineage identity of 65 bytes {:?}, with the console for name-lineage {:?}, with a handle not held {:?}; held as before: {as_before}",
        lineage.0, lineage.1, lineage.2
    );
    check(sizes == (Some(OverQuota), Some(OverQuota), Some(OverQuota)) && unread == (Some(BadArgument), Some(BadArgument)));
    check(beyond == Some(NotCleared) && lineage == (Some(TooLarge), Some(NoRight), Some(NoCapability)) && as_before);

    // a, named and labelled 7, each number named more than once; u, with nothing named but a
    // lineage identity too long and not mapped, which without the handle is not looked at.
    let drops_7 = unit::create_declassify(first::DECLASSIFY, 7).unwrap();
    let drops_8 = unit::create_declassify(first::DECLASSIFY, 8).unwrap();
    let made = (
        unit::create_declassify(drops_7, 8).err(),
        unit::create_declassify(drops_7, 7).and_then(unit::drop_capability),
        unit::create_declassify(first::CONSOLE, 7).err(),
        unit::create_declassify(999, 7).err(),
        unit::derive(drops_7, 0).and_then(unit::drop_capability),
        unit::derive(drops_7, right::READ).err(),
    );
    println!(
        "smoke: create-declassify from one for 7: for 8 {:?}, for 7 {:?}; from the console {:?}, from no handle {:?}; derive of it {:?}, with a right {:?}",
        made.0, made.1, made.2, made.3, made.4, made.5
    );
    check(made == (Some(NoRight), Ok(()), Some(BadArgument), Some(NoCapability), Ok(()), Some(NoRight)));

    let job_1 = b"job-1/n1/1";
    let image = Pass { handle: first::IMAGE, rights: right::READ };
    let pass_a = [calls(to_a), calls(at_b), calls(at_c), Pass { handle: drops_7, rights: 0 }, image];
    let a = create_stamped(ACTOR, &pass_a, name(job_1), list(&[7, 7]), list(&[8, 7, 7]), abi::NO_HANDLE).unwrap();
    let u = create_stamped(ACTOR, &[calls(to_u)], (UNMAPPED, 65, abi::NO_HANDLE), none, none, abi::NO_HANDLE).unwrap();
    let (a_id, u_id) = (facts(a).id, facts(u).id);
    let mut from_a = hear(to_a);
    let from_u = hear(to_u);
    let more = facts(a).held.wrapping_sub(facts(u).held);
    let stamped = from_a.from(a_id, job_1, &[7]) && from_u.from(u_id, b"", &[]);
    println!(
        "smoke: a unit named job-1/n1/1 and labelled 7 calls: the stamp names unit {} ({a_id} created), {:?}, {} label(s), the first {}; its own stamp says the same, and the receiver holds its labels: {stamped}",
        from_a.stamp.unit,
        core::str::from_utf8(&from_a.stamp.lineage[..from_a.stamp.lineage_length.min(64) as usize]),
        from_a.stamp.labels,
        from_a.labels[0]
    );
    println!("smoke: its labels and its clearance cost it {} KiB more than a unit with none holds", more >> 10);
    check(stamped && more == 2 * abi::PAGE);
    tell(&from_u, ENDS, 0, 0);

    // Who names a lineage identity (FS-40), and what a creator may give (FS-43): a holds no
    // name-lineage, the label 7 and a clearance of 7 and 8.
    tell(&from_a, CREATES, 0, 0);
    let mut inherited = false;
    let mut created = None;
    for _ in 0..2 {
        let heard = hear(to_a);
        if heard.stamp.unit == a_id {
            created = Some(abi::Refusal::from_status(heard.report.result[0]));
            from_a = heard;
        } else {
            inherited = heard.from(heard.stamp.unit, job_1, &[7]) && heard.stamp.unit > a_id;
            tell(&heard, ENDS, 0, 0);
        }
    }
    let mut given = [0u64; 4];
    for which in 1..=4 {
        from_a = ask(to_a, &from_a, CREATES, which, 0);
        given[which as usize - 1] = from_a.report.result[0];
    }
    println!(
        "smoke: a, without name-lineage, creates a unit naming job-9/n9/9: refused {:?}; it carries a's identity and label: {inherited}",
        created.flatten()
    );
    println!(
        "smoke: a creates with no label {:?}, a clearance of 7 and 9 {:?}, the labels 7 and 8 cleared for 7 {:?}, cleared for every label {:?}",
        abi::Refusal::from_status(given[0]),
        abi::Refusal::from_status(given[1]),
        abi::Refusal::from_status(given[2]),
        abi::Refusal::from_status(given[3])
    );
    check(inherited && created == Some(None) && given == [refused(NotCleared); 4]);

    // The check at delivery (FS-41) and what follows it (FS-42): b is cleared for 7, c for
    // nothing. Each receives on an endpoint of the first unit's.
    let job_2 = b"job-2/n4/2";
    let pass_b = [calls(to_b), calls(at_c), receives(at_b), Pass { handle: drops_8, rights: 0 }];
    let faults = unit::create_endpoint(first::SELF).unwrap();
    let pass_c = [calls(to_c), calls(at_n), receives(at_c), receives(faults)];
    let b = create_stamped(ACTOR, &pass_b, name(job_2), none, list(&seven), abi::NO_HANDLE).unwrap();
    let c = create_stamped(ACTOR, &pass_c, UNNAMED, none, none, abi::NO_HANDLE).unwrap();
    let (b_id, c_id) = (facts(b).id, facts(c).id);
    let (mut from_b, mut from_c) = (hear(to_b), hear(to_c));
    check(from_b.from(b_id, job_2, &[]) && from_c.from(c_id, b"", &[]));
    tell(&from_c, SERVES, 2, 0);
    tell(&from_b, SERVES, 2, 0);
    from_a = ask(to_a, &from_a, CALLS, 2, 0);
    let to_uncleared = from_a.says(&[refused(NotCleared), 0, 1, 0]);
    let uncleared = abi::Refusal::from_status(from_a.report.result[0]);
    from_a = ask(to_a, &from_a, CALLS, 1, 0);
    let to_cleared = from_a.says(&[0, 16, 0, b_id, 1, 7]);
    from_b = hear(to_b);
    let received = from_b.says(&[0, 0, refused(NoCapability), a_id, 1, 7, 16]) && from_b.from(b_id, job_2, &[7]);
    println!(
        "smoke: a, labelled 7, calls c, cleared for nothing: {:?}, its reply buffer untouched: {}; calls b, cleared for 7: {:?}, the reply stamped unit {} with {} label(s)",
        uncleared,
        to_uncleared,
        abi::Refusal::from_status(from_a.report.result[0]),
        from_a.report.result[3],
        from_a.report.result[4]
    );
    println!(
        "smoke: b received it stamped unit {} with {} label(s), the first {}; a second reply on the handle: {:?}; b's own stamp now carries {} label(s), the first {}",
        from_b.report.result[3],
        from_b.report.result[4],
        from_b.report.result[5],
        abi::Refusal::from_status(from_b.report.result[2]),
        from_b.report.labels,
        from_b.report.first[0]
    );
    check(to_uncleared && to_cleared && received);

    // b, which now holds 7, is refused where a was; it has no capability to drop the label.
    from_b = ask(to_b, &from_b, CALLS, 1, 0);
    let follows = from_b.says(&[refused(NotCleared), 0, 1]);
    let mut drops = [0u64; 3];
    for (index, handle) in [999, 3, 0].into_iter().enumerate() {
        from_b = ask(to_b, &from_b, DROPS, 7, handle);
        drops[index] = from_b.report.result[0];
    }
    from_b = ask(to_b, &from_b, CALLS, 1, 0);
    let kept = from_b.says(&[refused(NotCleared), 0, 1]) && from_b.from(b_id, job_2, &[7]);
    println!(
        "smoke: b then calls c: refused not-cleared: {follows}; b drops 7 with no handle {:?}, with a capability for 8 {:?}, with an endpoint {:?}; its call to c still refused, its label kept: {kept}",
        abi::Refusal::from_status(drops[0]),
        abi::Refusal::from_status(drops[1]),
        abi::Refusal::from_status(drops[2])
    );
    check(follows && kept && drops == [refused(NoCapability), refused(NoRight), refused(BadArgument)]);

    // a drops 7 with its capability for it, and its call to c is delivered: the first thing
    // c receives, so nothing of the two calls refused reached it.
    from_a = ask(to_a, &from_a, DROPS, 7, 3);
    let dropped = from_a.says(&[0]) && from_a.from(a_id, job_1, &[]);
    from_a = ask(to_a, &from_a, CALLS, 2, 0);
    let delivered = from_a.says(&[0, 16, 0, c_id, 0]);
    from_c = hear(to_c);
    let first_received = from_c.says(&[0, 0, refused(NoCapability), a_id, 0, 0, 16]);
    let revoked = unit::revoke(drops_7);
    from_a = ask(to_a, &from_a, DROPS, 7, 3);
    let without = abi::Refusal::from_status(from_a.report.result[0]);
    println!(
        "smoke: a drops 7 with its capability: {dropped}; its call to c is then delivered: {delivered}, the first call c received: {first_received}; the capability revoked ({revoked:?}), a's next drop: {without:?}"
    );
    check(dropped && delivered && first_received && without == Some(NoCapability));

    // A reply is checked as a call is (FS-41): n holds 9, and c, cleared for nothing, calls it.
    let nine = [9u64];
    let pass_n = [calls(to_n), calls(to_n), receives(at_n)];
    let n = create_stamped(ACTOR, &pass_n, UNNAMED, list(&nine), list(&nine), abi::NO_HANDLE).unwrap();
    let mut from_n = hear(to_n);
    tell(&from_n, SERVES, 2, 0);
    from_c = ask(to_c, &from_c, CALLS, 1, 0);
    from_n = hear(to_n);
    let caller = from_c.says(&[refused(NotCleared), 0, 1, 0, 0]) && from_c.from(c_id, b"", &[]);
    let replier = from_n.says(&[0, refused(NotCleared), refused(NoCapability), c_id, 0, 0, 16]);
    println!(
        "smoke: c calls n, labelled 9: n receives it and its reply is {:?}, the handle then {:?}; c's call returns {:?}, no byte of the reply in its buffer and no label taken: {caller}",
        abi::Refusal::from_status(from_n.report.result[1]),
        abi::Refusal::from_status(from_n.report.result[2]),
        abi::Refusal::from_status(from_c.report.result[0])
    );
    check(caller && replier);

    // A fault message is checked the same way (FS-41, FS-45): c receives where the faults of
    // units labelled 7 go. One faults before c receives and one after; both are ended, and
    // the first thing c receives there is a call of the first unit's.
    let early = create_stamped(5, &[], UNNAMED, list(&seven), list(&seven), faults).unwrap();
    let waited = settled(early) == Ok(abi::state::FAULTED);
    tell(&from_c, SERVES, 3, 0);
    let early_gone = gone(early);
    let late = create_stamped(5, &[], UNNAMED, list(&seven), list(&seven), faults).unwrap();
    let late_gone = gone(late);
    let plain = call_plain(faults);
    from_c = hear(to_c);
    let nothing = from_c.says(&[0, 0, refused(NoCapability), 1, 0, 0, 16]) && from_c.from(c_id, b"", &[]);
    println!(
        "smoke: units labelled 7 fault, their faults going where c receives: one before c receives (kept as faulted: {waited}) is ended: {early_gone}, one after is ended: {late_gone}; c received nothing of them: {nothing} (the first unit's call: {plain:?})"
    );
    check(waited && early_gone && late_gone && nothing && plain.is_ok());

    // And to a receiver that is cleared it arrives, with the labels, which the receiver takes.
    let third = create_stamped(5, &[], UNNAMED, list(&seven), list(&seven), faults).unwrap();
    let third_id = facts(third).id;
    let mut fault = Fault { unit: 0, kind: 0, address: 0 };
    let mut labels = [0u64; 4];
    let mut receive = receive_with(Buffer { bytes: &raw mut fault as u64, most_bytes: 24, ..NOWHERE });
    receive.stamp = unit::asking(&mut labels);
    let result = unit::receive(faults, &mut receive);
    let took = clean();
    let told = fault.unit == third_id && fault.address == UNMAPPED && receive.reply == abi::NO_HANDLE;
    println!(
        "smoke: the first unit receives such a fault: {result:?}, as expected: {told}, stamped unit {} with {} label(s), the first {}; it then held {took} label(s)",
        receive.stamp.unit, receive.stamp.labels, labels[0]
    );
    check(result.is_ok() && told && receive.stamp.unit == third_id && receive.stamp.labels == 1 && labels[0] == 7 && took == 1);

    // At most 256 labels (FS-62): w holds 1 to 256 and is cleared for 1 to 300, as x and y
    // are. x, labelled 5, calls it and takes its labels with the reply; y, labelled 257, is
    // refused; then the first unit, with none, is received.
    let pass_w = [calls(to_w), calls(to_w), receives(at_w)];
    let w = create_stamped(ACTOR, &pass_w, UNNAMED, list(&many[..256]), list(&many), abi::NO_HANDLE).unwrap();
    let x = create_stamped(ACTOR, &[calls(to_x), calls(at_w)], UNNAMED, list(&many[4..5]), list(&many), abi::NO_HANDLE).unwrap();
    let y = create_stamped(ACTOR, &[calls(to_y), calls(at_w)], UNNAMED, list(&many[256..257]), list(&many), abi::NO_HANDLE).unwrap();
    let (w_id, x_id, y_id) = (facts(w).id, facts(x).id, facts(y).id);
    let mut from_w = hear(to_w);
    let full = from_w.from(w_id, b"", &many[..256]);
    tell(&from_w, SERVES, 2, 0);
    let mut from_x = hear(to_x);
    from_x = ask(to_x, &from_x, CALLS, 1, 0);
    from_w = hear(to_w);
    let within = from_x.says(&[0, 16, 0, w_id, 256, 1]) && from_x.from(x_id, b"", &many[..256]);
    let within = within && from_w.says(&[0, 0, refused(NoCapability), x_id, 1, 5, 16]) && from_w.from(w_id, b"", &many[..256]);
    tell(&from_w, SERVES, 2, 0);
    let mut from_y = hear(to_y);
    from_y = ask(to_y, &from_y, CALLS, 1, 0);
    let over = from_y.says(&[refused(OverQuota), 0, 1, 0, 0]) && from_y.from(y_id, b"", &many[256..257]);
    let plain = call_plain(at_w);
    from_w = hear(to_w);
    let alone = from_w.says(&[0, 0, refused(NoCapability), 1, 0, 0, 16]) && from_w.from(w_id, b"", &many[..256]);
    println!(
        "smoke: a unit with the labels 1 to 256 (as stamped, four of them asked for: {full}) receives a call labelled 5, and its caller takes its labels: {within}; one labelled 257 is {:?}, nothing received: {over}; its stamp carries 1 to 256 alone: {alone}",
        abi::Refusal::from_status(from_y.report.result[0])
    );
    check(full && within && over && alone && plain.is_ok());

    // No call changed a's id or its lineage identity (FS-38), and an id is used once (FS-39).
    from_a = ask(to_a, &from_a, STAMPS, 0, 0);
    let same = from_a.from(a_id, job_1, &[]);
    let (mut last, mut rising) = (y_id, true);
    for _ in 0..1000 {
        let unit = create(&MANY[..9]).unwrap();
        let id = facts(unit).id;
        rising &= id > last;
        last = id;
        let _ = (unit::end(unit), unit::drop_capability(unit));
    }
    println!("smoke: a's stamp after all this names the same unit and identity: {same}; 1,000 units created and ended, each id above the last: {rising} (the last {last})");
    check(same && rising);

    // Nothing is left behind, and no page of a label is charged to no one (FS-30).
    let mut asked = 0;
    let exact = charged(w, &mut asked);
    let probe = create(&MANY[..9]).unwrap();
    for unit in [a, b, c, n, u, w, x, y, early, late, third] {
        let _ = (unit::end(unit), unit::drop_capability(unit));
    }
    for handle in endpoints.into_iter().chain([faults, drops_7, drops_8]) {
        let _ = unit::drop_capability(handle);
    }
    let exact = exact && charged(probe, &mut asked);
    let _ = (unit::end(probe), unit::drop_capability(probe));
    let more = held(&mut ids).wrapping_sub(before) as i64;
    let left = clean() == 0 && more == 0 && free_slot() == table && exact;
    println!("smoke: area 1.6: the first unit holds no label, and its account ({more} bytes more) and table are as before: {left} (the kernel asked {asked} time(s))");
    check(left);
    println!("smoke: area 1.6: every check as expected: {good}");
}

// ---- Area 1.7: faults, and what a unit cannot do to the kernel ---------------------------------

/// Area 1.7's units, by the number of capabilities each is passed: one that counts in one
/// thread and faults in another; a bystander that calls an echo for ever and counts its
/// answers; the echo; one that makes seeded system calls; one without the console that tries
/// to be heard; one that single-steps itself; and one that waits in a `receive` for ever.
const COUNTS: u64 = 23;
const BYSTANDER: u64 = 24;
const ECHO: u64 = 25;
const SEEDED: u64 = 26;
const UNHEARD: u64 = 27;
const STEPPER: u64 = 28;
const SLEEPER: u64 = 29;
/// One that calls once, with 8 bytes and a capability, and one that sets the processor's
/// alignment-check flag and is interrupted, calls and faults with it set.
const CALLS_ONCE: u64 = 30;
const FLAGGED: u64 = 31;

const RW: u64 = right::READ | right::WRITE;

/// A 64-bit number in a page shared with another unit.
fn word(page: u64, index: u64) -> u64 {
    // SAFETY: every caller has the page mapped, readable.
    unsafe { read_volatile((page + index * 8) as *const u64) }
}

fn set_word(page: u64, index: u64, value: u64) {
    // SAFETY: every caller has the page mapped, writable.
    unsafe { write_volatile((page + index * 8) as *mut u64, value) }
}

/// The second thread of a unit that counts: once the first has counted, it notes the clock
/// and faults in the way the shared page's word 1 says; told 0, it only gives the processor up.
extern "C" fn faults_beside() -> ! {
    while word(SHARED, 0) < 1000 {
        unit::yield_now();
    }
    set_word(SHARED, 2, clock());
    // SAFETY: none: each of these is a fault the kernel must answer (FS-45).
    unsafe {
        match word(SHARED, 1) {
            0 => {}
            1 => smoke_privileged(),
            2 => smoke_divide(),
            _ => {
                read_volatile(UNMAPPED as *const u64);
            }
        }
    }
    loop {
        unit::yield_now();
    }
}

/// Counts in the page it shares with its creator, its handle 0, while another thread of it
/// faults (FS-45). Its handle 1 is itself.
fn counts() {
    const STACK: u64 = 0x5000_0000;
    let started = (|| {
        unit::map(0, SHARED, RW)?;
        let stack = unit::create_memory(1, 2)?;
        unit::map(stack, STACK, RW)?;
        unit::start_thread(1, faults_beside, STACK + 2 * abi::PAGE)
    })();
    if started.is_err() {
        return;
    }
    let mut count = 0u64;
    loop {
        count += 1;
        set_word(SHARED, 0, count);
    }
}

/// Calls the echo on its handle 1 for ever, and counts in the page it shares with its
/// creator, its handle 0: in word 0 the calls answered as they must be, in word 1 the others.
fn bystander() {
    if unit::map(0, SHARED, RW).is_err() {
        return;
    }
    let mut number = 0u64;
    loop {
        number += 1;
        let mut answer = 0u64;
        let mut call = call_with(
            Message { bytes: &raw const number as u64, length: 8, ..NOTHING },
            Buffer { bytes: &raw mut answer as u64, most_bytes: 8, ..NOWHERE },
        );
        let answered = unit::call(1, &mut call).is_ok() && call.reply_length == 8 && answer == number.wrapping_mul(3);
        let slot = u64::from(!answered);
        set_word(SHARED, slot, word(SHARED, slot) + 1);
    }
}

/// Answers each call on its handle 0 with three times the number it carried.
fn echo() {
    loop {
        let mut number = 0u64;
        let mut receive = receive_with(Buffer { bytes: &raw mut number as u64, most_bytes: 8, ..NOWHERE });
        if unit::receive(0, &mut receive).is_err() {
            return;
        }
        let answer = number.wrapping_mul(3);
        let _ = unit::reply(receive.reply, &Message { bytes: &raw const answer as u64, length: 8, ..NOTHING });
    }
}

/// A unit that holds no console with the right to write, and tries to be heard all the same
/// (FS-48): every system call but `exit`, with its bytes as every argument. Its handle 0 is
/// the console without `write`, its handle 1 itself.
fn unheard() {
    static BYTES: [u8; 8] = *b"from b\n\0";
    let at = BYTES.as_ptr() as u64;
    for handle in [0, 1, 2] {
        let _ = unit::raw(abi::call::WRITE_CONSOLE, handle, at, 7, 0, 0, 0);
    }
    // `start-thread` last: the thread it may start faults, and the unit is ended.
    let last = abi::call::START_THREAD;
    for number in (1..=abi::call::LAST + 1).filter(|&number| number != last).chain([last]) {
        for handle in [0, 1, 2, 999, abi::NO_HANDLE] {
            let _ = unit::raw(number, handle, at, 7, at, 7, at);
            let _ = unit::raw(number, at, 7, at, 7, at, 7);
            let _ = unit::raw(number, handle, 7, at, 7, at, 7);
        }
    }
}

/// Sets the flag that makes the processor trap after each instruction, first before a
/// system call, which must return as any other, then before an instruction of its own, where
/// the unit faults: a unit cannot make the kernel be stepped (FS-47).
fn stepper() {
    // SAFETY: none: the second half is a fault the kernel must answer (FS-45).
    unsafe {
        core::arch::asm!(
            "pushfq", "or qword ptr [rsp], 0x100", "popfq", "syscall",
            "pushfq", "or qword ptr [rsp], 0x100", "popfq", "nop", "nop",
            inout("rax") abi::call::YIELD => _, out("rcx") _, out("r11") _, out("rdx") _,
        );
    }
}

/// Calls its handle 0 once, with 8 bytes and its handle 1, then only gives the processor up.
fn calls_once() {
    let (bytes, handles) = (*b"whole 78", [1u64]);
    let message = Message { bytes: bytes.as_ptr() as u64, length: 8, capabilities: handles.as_ptr() as u64, capability_count: 1 };
    let _ = unit::call(0, &mut call_with(message, NOWHERE));
    loop {
        unit::yield_now();
    }
}

/// Sets the alignment-check flag again and again for some tens of milliseconds, so that
/// timer interrupts find it set; then makes a system call with it set, and faults with it
/// set. With the flag set the kernel's protection against touching a unit's memory is off,
/// unless every entry clears it (FS-53).
fn flagged() {
    // SAFETY: the flag changes nothing for the unit itself. The last read is the fault that
    // ends it.
    unsafe {
        for _ in 0..2_000_000u32 {
            core::arch::asm!("pushfq", "or qword ptr [rsp], 0x40000", "popfq");
        }
        core::arch::asm!(
            "pushfq", "or qword ptr [rsp], 0x40000", "popfq", "syscall",
            "pushfq", "or qword ptr [rsp], 0x40000", "popfq", "mov rax, [{unmapped}]",
            unmapped = in(reg) UNMAPPED,
            inout("rax") abi::call::YIELD => _, out("rcx") _, out("r11") _, out("rdx") _,
        );
    }
}

/// xorshift64*: the numbers a seed gives, the same on every run.
struct Seeded(u64);

impl Seeded {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, count: u64) -> u64 {
        (self.next() >> 32) % count
    }

    fn of(&mut self, pool: &[u64]) -> u64 {
        pool[self.below(pool.len() as u64) as usize]
    }
}

/// What the unit of seeded system calls is passed, in this order, and then the image again
/// up to `SEEDED` capabilities: one capability of each kind there is.
mod held {
    /// The page it counts in, shared with its creator: word 0 the calls it made, word 1 its
    /// seed, words 8 to 29 how often it made each call (the last for a number that is none),
    /// words 32 to 40 how often each status came back (the last for one that is none),
    /// words 64 to 84 how often each call succeeded.
    pub const PAGE: u64 = 0;
    pub const ITSELF: u64 = 1;
    /// Without the right to write: what it would write is not for the serial port.
    pub const CONSOLE: u64 = 2;
    pub const NAME_LINEAGE: u64 = 3;
    pub const IMAGE: u64 = 4;
    pub const DECLASSIFY: u64 = 5;
    /// An endpoint of its creator's, which no one else calls or receives on.
    pub const ENDPOINT: u64 = 6;
    pub const MEMORY: u64 = 7;
    /// A unit that waits for ever, with `read` and `end`.
    pub const UNIT: u64 = 8;
    pub const CALLS: u64 = 8;
    pub const STATUSES: u64 = 32;
    pub const SUCCESSES: u64 = 64;
}

/// The endpoints the seeded unit's two other threads serve and call, and the one each waits
/// on for ever once its own is gone: so that the unit's creator sees them wait, not run.
static SEEDED_SERVED: AtomicU64 = AtomicU64::new(0);
static SEEDED_CALLED: AtomicU64 = AtomicU64::new(0);
static SEEDED_PARKED: AtomicU64 = AtomicU64::new(0);

fn park() {
    let _ = unit::receive(SEEDED_PARKED.load(Relaxed), &mut receive_with(NOWHERE));
    unit::yield_now();
}

/// Answers each call on the unit's own endpoint with the bytes it carried, and drops the
/// capabilities: so that a seeded `call` is delivered, and replied to.
extern "C" fn seeded_server() -> ! {
    let mut bytes = [0u8; 4096];
    let mut handles = [0u64; 8];
    loop {
        let buffer = Buffer { bytes: bytes.as_mut_ptr() as u64, most_bytes: 4096, capabilities: handles.as_mut_ptr() as u64, most_capabilities: 8 };
        let mut receive = receive_with(buffer);
        if unit::receive(SEEDED_SERVED.load(Relaxed), &mut receive).is_err() {
            park();
            continue;
        }
        for handle in &handles[..(receive.capability_count as usize).min(8)] {
            let _ = unit::drop_capability(*handle);
        }
        // The message of a fault has no one to reply to.
        if receive.reply == abi::NO_HANDLE {
            continue;
        }
        let all = Message { bytes: bytes.as_ptr() as u64, length: receive.length.min(4096), ..NOTHING };
        if unit::reply(receive.reply, &all).is_err() && unit::reply(receive.reply, &NOTHING).is_err() {
            let _ = unit::drop_capability(receive.reply);
        }
    }
}

/// Calls the unit's other endpoint for ever: so that a seeded `receive` has a call to
/// receive, and a reply capability to do things with.
extern "C" fn seeded_caller() -> ! {
    let mut number = 0u64;
    loop {
        number += 1;
        let mut answer = [0u8; 64];
        let mut call = call_with(
            Message { bytes: &raw const number as u64, length: 8, ..NOTHING },
            Buffer { bytes: answer.as_mut_ptr() as u64, most_bytes: 64, ..NOWHERE },
        );
        if unit::call(SEEDED_CALLED.load(Relaxed), &mut call).is_err() {
            park();
        }
    }
}

/// The kinds of number a seeded argument or field is drawn as.
#[derive(Clone, Copy, PartialEq)]
enum Draw {
    Handle,
    /// A handle, or as often the endpoint the server serves, the one the caller calls, the
    /// reply handle last received, the image, or no handle.
    Served,
    Called,
    Reply,
    Image,
    Memory,
    Optional,
    Address,
    /// An address, or more often that of the structure, of the list or of the buffer in the
    /// unit's own area.
    Structure,
    List,
    Bytes,
    Length,
    Small,
    /// A count that is none half the time.
    Few,
    Rights,
    /// Where to map; where a thread enters, and its stack.
    Place,
    Entry,
    Stack,
    Quota,
    Share,
    Wild,
}

/// What the seeded numbers are drawn from.
struct Pools<'a> {
    handles: &'a [u64],
    addresses: &'a [u64],
    places: &'a [u64],
    entries: &'a [u64],
    stacks: &'a [u64],
    area: u64,
    served: u64,
    called: u64,
}

const LIST: u64 = 4096;
const BYTES: u64 = 8192;

impl Pools<'_> {
    fn draw(&self, seeded: &mut Seeded, kind: Draw, recent: &[u64; 8], reply: u64) -> u64 {
        use Draw::*;
        const ALL: [Draw; 8] = [Handle, Address, Length, Small, Rights, Place, Wild, Optional];
        const LENGTHS: [u64; 26] = [
            0, 0, 1, 2, 7, 8, 9, 16, 24, 32, 64, 80, 88, 255, 256, 257, 1024, 1025, 4095, 4096, 4097, 8192,
            1 << 32, u64::MAX, abi::EVERY_LABEL, 3,
        ];
        const RIGHTS: [u64; 16] = [
            0, right::READ, right::WRITE, right::MAP, right::CALL, right::RECEIVE, right::END, right::CREATE, RW,
            right::READ | right::MAP, RW | right::MAP, right::CALL | right::RECEIVE,
            right::READ | right::END | right::CREATE, right::ALL, 128, u64::MAX,
        ];
        const QUOTAS: [u64; 8] = [0, 64 * abi::PAGE, 256 * abi::PAGE, 256 * abi::PAGE, abi::PAGE + 1, 1 << 20, 1 << 20, u64::MAX];
        const SHARES: [u64; 8] = [0, 1, 1, 2, 5, 100, 101, u64::MAX];
        // One in eight is of another kind than the call asks for.
        let kind = if seeded.below(8) == 0 { ALL[seeded.below(8) as usize] } else { kind };
        let or = |seeded: &mut Seeded, often: u64, otherwise: Draw| {
            if seeded.below(2) == 0 { often } else { self.draw(seeded, otherwise, recent, reply) }
        };
        match kind {
            Handle => match seeded.below(10) {
                0..=5 => seeded.of(self.handles),
                6..=7 => seeded.of(recent),
                // A slot by its number, of any generation, to be moved or not.
                8 => seeded.below(64) | seeded.below(3) << 32 | if seeded.below(4) == 0 { abi::MOVE } else { 0 },
                _ => [abi::NO_HANDLE, abi::ITSELF, 999, seeded.next()][seeded.below(4) as usize],
            },
            Served => or(seeded, self.served, Handle),
            Called => or(seeded, self.called, Handle),
            Reply => or(seeded, reply, Handle),
            Image => or(seeded, held::IMAGE, Handle),
            Memory => or(seeded, held::MEMORY, Handle),
            Optional => or(seeded, abi::NO_HANDLE, Handle),
            Address => match seeded.below(8) {
                0 => seeded.next(),
                1 => seeded.of(self.addresses).wrapping_add(seeded.below(64)),
                _ => seeded.of(self.addresses),
            },
            Structure => or(seeded, self.area, Address),
            List => or(seeded, self.area + LIST, Address),
            Bytes => or(seeded, self.area + BYTES, Address),
            Length => if seeded.below(8) == 0 { seeded.next() } else { seeded.of(&LENGTHS) },
            Small => seeded.below(32),
            Few => [0, 0, 0, 0, 1, 2, abi::EVERY_LABEL, seeded.below(32)][seeded.below(8) as usize],
            Rights => if seeded.below(8) == 0 { seeded.next() } else { seeded.of(&RIGHTS) },
            Place => seeded.of(self.places),
            Entry => seeded.of(self.entries),
            Stack => seeded.of(self.stacks),
            Quota => seeded.of(&QUOTAS),
            Share => seeded.of(&SHARES),
            Wild => seeded.next(),
        }
    }
}

/// Makes system calls with seeded numbers, arguments and structures until it ends, faults or
/// waits for ever, which its creator sees and makes it anew (FS-47). Most draws are of the
/// kind the call takes, so that the kernel is reached past its first check; the rest are not.
fn seeded() {
    use Draw::*;
    use abi::call;
    const AREA: u64 = 0x7100_0000;
    const STACKS: u64 = 0x7400_0000;
    // Only under the first unit: a unit that a seeded `create-unit` made of this image, with
    // as many capabilities, stops here.
    if unit::read_unit(held::ITSELF, &mut []).map_or(true, |facts| facts.creator != 1) {
        return;
    }
    let made = (|| {
        unit::map(held::PAGE, SHARED, RW)?;
        let served = unit::create_endpoint(held::ITSELF)?;
        let called = unit::create_endpoint(held::ITSELF)?;
        SEEDED_SERVED.store(served, Relaxed);
        SEEDED_CALLED.store(called, Relaxed);
        SEEDED_PARKED.store(unit::create_endpoint(held::ITSELF)?, Relaxed);
        // The area the structures are written in, of four pages: nothing of the unit's own
        // is in it, so the kernel may write there whatever the calls make it write.
        let area = unit::create_memory(held::ITSELF, 4)?;
        unit::map(area, AREA, RW)?;
        for (index, entry) in [seeded_server as extern "C" fn() -> !, seeded_caller].into_iter().enumerate() {
            let stack = unit::create_memory(held::ITSELF, 4)?;
            let at = STACKS + index as u64 * 0x10_0000;
            unit::map(stack, at, RW)?;
            unit::start_thread(held::ITSELF, entry, at + 4 * abi::PAGE)?;
        }
        Ok::<_, abi::Refusal>((served, called))
    })();
    let Ok((served, called)) = made else { return };

    let handles = [
        held::ITSELF, held::ITSELF, held::CONSOLE, held::NAME_LINEAGE, held::IMAGE, held::IMAGE, held::DECLASSIFY,
        held::ENDPOINT, held::MEMORY, held::UNIT, held::UNIT, served, served, called, called, 9,
    ];
    let addresses = [
        0, 8, UNMAPPED, KERNEL, PHYSICAL, abi::USER_END - 8, abi::USER_END, 0x8000_0000_0000, u64::MAX - 7,
        // Its own code, which it may read and not write; the upper half of the page it counts
        // in; the end of the area, where what is longer than four bytes is not mapped.
        seeded as *const () as u64, SHARED + 2048, AREA + 4 * abi::PAGE - 4,
        AREA, AREA, AREA + 1, AREA + 8, AREA + 64, AREA + 512, AREA + LIST, AREA + BYTES, AREA + BYTES + 4000,
    ];
    // Where to map. Never the page it counts in: a place is drawn as an address now and
    // then, and what the kernel then rightly writes there would be taken for a count.
    let places = [
        0, abi::PAGE, 0x1_0000, 0x7200_0000, 0x7200_1000, 0x7210_0000, 0x7300_0000_0000, 0x7200_0800, AREA,
        STACKS, abi::USER_END - abi::PAGE, abi::STACK_TOP - abi::PAGE, KERNEL,
    ];
    let entries = [seeded_server as *const () as u64, seeded_caller as *const () as u64, smoke_idler as *const () as u64, smoke_idler as *const () as u64, 0, KERNEL, UNMAPPED];
    let stacks = [0, 0x1_0000, STACKS + 4 * abi::PAGE, AREA + 4 * abi::PAGE, abi::USER_END, UNMAPPED, KERNEL];
    let pools = Pools { handles: &handles, addresses: &addresses, places: &places, entries: &entries, stacks: &stacks, area: AREA, served, called };

    // What each call takes as its first three arguments, and how the structure it reads is
    // laid out, as kinds of number.
    const CALL: &[Draw] = &[
        Bytes, Length, List, Small, Bytes, Length, List, Small, Wild, Wild, Wild, Wild, Wild, Wild, Wild, Wild, Wild, Wild,
        Wild, Wild, Wild, List, Length,
    ];
    const RECEIVE: &[Draw] = &[
        Bytes, Length, List, Small, Wild, Wild, Wild, Wild, Wild, Wild, Wild, Wild, Wild, Wild, Wild, Wild, Wild, Wild,
        Wild, List, Length,
    ];
    const CREATE: &[Draw] = &[Image, Quota, Share, Bytes, Length, Optional, List, Few, List, Few, Optional, List, Few];
    const STAMP: &[Draw] = &[Wild, Wild, Wild, Wild, Wild, Wild, Wild, Wild, Wild, Wild, Wild, List, Length];
    const NONE: &[Draw] = &[];
    let takes = |number: u64| -> ([Draw; 3], &'static [Draw]) {
        match number {
            call::STAMP => ([Structure, Wild, Wild], STAMP),
            call::DERIVE => ([Handle, Rights, Wild], NONE),
            call::DROP | call::REVOKE | call::END | call::CREATE_ENDPOINT => ([Handle, Wild, Wild], NONE),
            call::CREATE_MEMORY => ([Handle, Small, Wild], NONE),
            call::MAP => ([Memory, Place, Rights], NONE),
            call::UNMAP => ([Memory, Place, Wild], NONE),
            call::CALL => ([Served, Structure, Wild], CALL),
            call::RECEIVE => ([Called, Structure, Wild], RECEIVE),
            call::REPLY => ([Reply, Structure, Wild], &CALL[..4]),
            call::CREATE_UNIT => ([Structure, Wild, Wild], CREATE),
            call::READ_UNIT | call::WRITE_CONSOLE => ([Handle, Bytes, Length], NONE),
            call::START_THREAD => ([Handle, Entry, Stack], NONE),
            call::DECLASSIFY | call::CREATE_DECLASSIFY | call::TEST_SEAM => ([Handle, Small, Wild], NONE),
            _ => ([Wild, Wild, Wild], NONE),
        }
    };

    let mut seeded = Seeded(word(SHARED, 1) | 1);
    let mut recent = [served; 8];
    let (mut reply, mut replies) = (abi::NO_HANDLE, false);
    let mut count = 0u64;
    loop {
        // The number: mostly a call's, `exit` seldom, so that a unit lives to hold things.
        let mut number = match seeded.below(40) {
            0 => seeded.next(),
            1 => call::LAST + 1 + seeded.below(1000),
            _ => seeded.below(call::LAST + 1),
        };
        if number == call::EXIT && seeded.below(64) != 0 {
            number = 1 + seeded.below(call::LAST);
        }
        let (kinds, layout) = takes(number);
        for (index, &kind) in layout.iter().enumerate() {
            set_word(AREA, index as u64, pools.draw(&mut seeded, kind, &recent, reply));
        }
        // The list a structure may name: handles, or handles and rights by turns, or labels.
        let passes = number == call::CREATE_UNIT;
        for index in 0..16 {
            let kind = if passes && index % 2 == 1 { Rights } else { Handle };
            set_word(AREA + LIST, index, pools.draw(&mut seeded, kind, &recent, reply));
        }
        let [mut a, mut b, c] = kinds.map(|kind| pools.draw(&mut seeded, kind, &recent, reply));
        // The caller waits for the reply to the call last received: a further `receive`
        // there would wait for ever, so most often it is the reply that is made.
        if number == call::RECEIVE && a == called && replies && seeded.below(4) != 0 {
            (number, a) = (call::REPLY, reply);
        }
        // The seams that stop the kernel do: they are no finding, and are not asked for.
        let stops = (abi::seam::PANIC..=abi::seam::DOUBLE_FAULT).contains(&b) || (abi::seam::JUMP_TO_UNIT..=abi::seam::INDEX).contains(&b);
        if number == call::TEST_SEAM && stops {
            b = 6;
        }
        let (d, e, f) = (seeded.next(), seeded.next(), seeded.next());
        count += 1;
        set_word(SHARED, 0, count);
        let made = held::CALLS + number.min(call::LAST + 1);
        set_word(SHARED, made, word(SHARED, made) + 1);
        let (status, value) = unit::raw(number, a, b, c, d, e, f);
        let came = held::STATUSES + status.min(8);
        set_word(SHARED, came, word(SHARED, came) + 1);
        if status == 0 {
            let succeeded = held::SUCCESSES + number.min(call::LAST + 1);
            set_word(SHARED, succeeded, word(SHARED, succeeded) + 1);
            match number {
                call::DERIVE | call::CREATE_MEMORY | call::CREATE_ENDPOINT | call::CREATE_UNIT | call::CREATE_DECLASSIFY => {
                    recent[seeded.below(8) as usize] = value;
                }
                call::RECEIVE if b == AREA => {
                    reply = word(AREA, 6);
                    replies = a == called && reply != abi::NO_HANDLE;
                    recent[seeded.below(8) as usize] = reply;
                }
                call::REPLY if a == reply => replies = false,
                _ => {}
            }
        }
    }
}

/// Spins for about `milliseconds`, by the processor's clock.
fn spin_for(per_millisecond: u64, milliseconds: u64) {
    let from = clock();
    while clock() - from < per_millisecond * milliseconds {
        core::hint::spin_loop();
    }
}

/// How many cycles the processor's clock counts in a millisecond, by this unit's use while
/// nothing else runs.
fn cycles_per_millisecond() -> u64 {
    let used = || unit::read_unit(first::SELF, &mut []).map_or(0, |facts| facts.used_nanoseconds);
    let (from, start) = (clock(), used());
    while used() - start < 20_000_000 {}
    (clock() - from) / 20
}

/// A unit of this image passed `count` capabilities, the first of them these.
fn create_role(count: u64, first: &[Pass], share: u64, quota: u64, fault: u64) -> Result<u64, abi::Refusal> {
    let mut pass = [Pass { handle: first::IMAGE, rights: right::READ }; 32];
    pass[..first.len()].copy_from_slice(first);
    create_as(first::IMAGE, &pass[..count as usize], quota, share, fault)
}

/// Area 1.7: a fault of any kind in any thread stops the unit and tells its creator (FS-45);
/// units that fault and a unit making seeded system calls leave a bystander answered (FS-46,
/// FS-47); an address not the caller's is refused wherever it is passed (FS-47); and the
/// console is reached through its capability alone (FS-48).
fn faults_and_kernel() {
    const PAGES: u64 = 0x4800_0000;
    let facts = |handle: u64| unit::read_unit(handle, &mut []);
    let mut all = true;
    let mut asked = 0;
    let rate = cycles_per_millisecond();
    // What this unit keeps until it ends is taken first: room in its table for the handles
    // that follow, and the page tables of the pages it shares with the units it makes. So
    // what it holds at the end can be held against what it holds from here.
    for handle in [(); 32].map(|()| unit::derive(first::SELF, 0).unwrap()) {
        let _ = unit::drop_capability(handle);
    }
    let memory = unit::create_memory(first::SELF, 3).unwrap();
    unit::map(memory, PAGES, RW).unwrap();
    let page = |index: u64| {
        let one = unit::create_memory(first::SELF, 1).unwrap();
        unit::map(one, PAGES + 0x10_0000 * (index + 1), RW).unwrap();
        (one, PAGES + 0x10_0000 * (index + 1))
    };
    let pages = [page(0), page(1), page(2)];
    let told = unit::create_endpoint(first::SELF).unwrap();
    let itself = Pass { handle: abi::ITSELF, rights: right::READ | right::CREATE };

    // `waiting` (read-unit): a unit whose one thread waits in a receive. It stays to the
    // end, as the unit the seam of the accounts is asked through.
    let nowhere = unit::create_endpoint(first::SELF).unwrap();
    let waits = |nowhere: u64| create_role(SLEEPER, &[Pass { handle: nowhere, rights: right::RECEIVE }], 1, 1 << 20, abi::NO_HANDLE).unwrap();
    let witness = waits(nowhere);
    let from = clock();
    while facts(witness).map_or(0, |facts| facts.waiting) == 0 && clock() - from < 1000 * rate {
        unit::yield_now();
    }
    let waiting = facts(witness).map_or(u64::MAX, |facts| facts.waiting);
    all &= waiting == 1 && facts(first::SELF).unwrap().waiting == 0;
    println!("smoke: area 1.7: a unit waiting in a receive reads as {waiting} thread waiting, this unit as {}", facts(first::SELF).unwrap().waiting);
    let before = facts(first::SELF).unwrap().held;
    let exact_before = charged(witness, &mut asked);

    // FS-45: each kind of fault, in a second thread, while the first counts.
    let (shared, at) = pages[0];
    let shares = Pass { handle: shared, rights: RW | right::MAP };
    let cases = [
        (3, "reads what it did not map", abi::fault::MEMORY, UNMAPPED),
        (1, "executes hlt", abi::fault::INSTRUCTION, smoke_privileged as *const () as u64),
        (2, "divides by zero", abi::fault::DIVIDE, smoke_divides as *const () as u64),
    ];
    for (way, what, kind, address) in cases {
        for index in 0..3 {
            set_word(at, index, 0);
        }
        set_word(at, 1, way);
        let unit = create_role(COUNTS, &[shares, itself], 10, 1 << 20, told).unwrap();
        // This thread waits in its `receive` when the fault comes.
        let (result, receive, fault) = receive_fault(told, 24);
        let late = (clock() - word(at, 2)) * 1000 / rate;
        let state = facts(unit).unwrap();
        let stopped_at = word(at, 0);
        spin_for(rate, 50);
        let as_said = result.is_ok() && fault.unit == state.id && fault.kind == kind && fault.address == address;
        let stopped = stopped_at >= 1000 && word(at, 0) == stopped_at && state.state == abi::state::FAULTED && state.waiting == 0;
        let good = as_said && stopped && receive.reply == abi::NO_HANDLE && late < 100_000;
        all &= good;
        println!(
            "smoke: area 1.7: a thread {what} beside one that counts: receive {result:?}, kind {} at {:#x}, {late} microseconds after; the count stopped at {stopped_at}, {} after 50 ms; as expected: {good}",
            fault.kind,
            fault.address,
            word(at, 0)
        );
        let _ = (unit::end(unit), unit::drop_capability(unit));
    }

    // A unit that sets the processor to trap after each instruction: the system call it
    // then makes returns, and the next instruction of its own is its fault.
    let stepper = create_role(STEPPER, &[], 10, 1 << 20, told).unwrap();
    let (result, _, fault) = receive_fault(told, 24);
    let good = result.is_ok() && fault.kind == abi::fault::INSTRUCTION;
    all &= good;
    println!("smoke: area 1.7: a unit that steps itself through a system call: receive {result:?}, kind {} at {:#x}; as expected: {good}", fault.kind, fault.address);
    let _ = (unit::end(stepper), unit::drop_capability(stepper));

    // FS-46: a bystander calls an echo, both with a share of 10, while 1,000 units fault.
    let (counted, bystander_at) = pages[1];
    let echoes = unit::create_endpoint(first::SELF).unwrap();
    let echo = create_role(ECHO, &[Pass { handle: echoes, rights: right::RECEIVE }], 10, 1 << 20, abi::NO_HANDLE).unwrap();
    let passes = [Pass { handle: counted, rights: RW | right::MAP }, Pass { handle: echoes, rights: right::CALL }];
    let bystander = create_role(BYSTANDER, &passes, 10, 1 << 20, abi::NO_HANDLE).unwrap();
    let answered = || word(bystander_at, 0);
    while answered() == 0 {
        unit::yield_now();
    }
    let used = |handle: u64| unit::read_unit(handle, &mut []).map_or(0, |facts| facts.used_nanoseconds);
    let (mut last, mut throughout, mut received) = (answered(), true, 0);
    let (from, used_before, start) = (clock(), used(bystander) + used(echo), answered());
    for round in 0..1000 {
        let unit = create_told(&MANY[..5 + round % 3], 1 << 20, told).unwrap();
        let (result, _, fault) = receive_fault(told, 24);
        received += u64::from(result.is_ok() && fault.kind == [abi::fault::MEMORY, abi::fault::INSTRUCTION, abi::fault::DIVIDE][round % 3]);
        let _ = (unit::end(unit), unit::drop_capability(unit));
        if round % 100 == 99 {
            throughout &= answered() > last;
            last = answered();
        }
    }
    let microseconds = (clock() - from) * 1000 / rate;
    let per_mille = (used(bystander) + used(echo) - used_before) / microseconds.max(1);
    let good = received == 1000 && throughout && word(bystander_at, 1) == 0;
    all &= good;
    println!(
        "smoke: area 1.7: 1,000 units faulted one after another, {received} faults received, in {} ms; the bystander had {} calls answered meanwhile, {} not, more at each hundred: {throughout}; it and its echo ran {per_mille} per mille of the time; as expected: {good}",
        microseconds / 1000,
        answered() - start,
        word(bystander_at, 1)
    );

    // FS-47: seeded system calls from a unit holding a capability of each kind, made anew
    // each time it ends, faults or waits for ever.
    // 250,000 calls from one seed, on every run; a build with `DROMOS_CALLS` or `DROMOS_SEED`
    // set makes as many as it says, from the seed it says.
    let number = |text: Option<&str>, otherwise: u64| text.and_then(|text| text.parse().ok()).unwrap_or(otherwise);
    let calls = number(option_env!("DROMOS_CALLS"), 250_000);
    let seed = number(option_env!("DROMOS_SEED"), 0x1707_5EED_0000_0001);
    let (tally, tally_at) = pages[2];
    let mut sleeper = waits(nowhere);
    let mute = unit::derive(first::CONSOLE, 0).unwrap();
    let quiet = unit::create_endpoint(first::SELF).unwrap();
    let object = unit::create_memory(first::SELF, 4).unwrap();
    let mut pass = [Pass { handle: first::IMAGE, rights: right::READ }; SEEDED as usize];
    pass[..9].copy_from_slice(&[
        Pass { handle: tally, rights: RW | right::MAP },
        itself,
        Pass { handle: mute, rights: 0 },
        Pass { handle: first::NAME_LINEAGE, rights: 0 },
        Pass { handle: first::IMAGE, rights: right::READ | right::MAP },
        Pass { handle: first::DECLASSIFY, rights: 0 },
        Pass { handle: quiet, rights: right::CALL | right::RECEIVE },
        Pass { handle: object, rights: RW | right::MAP },
        Pass { handle: sleeper, rights: right::READ | right::END },
    ]);
    for index in 0..128 {
        set_word(tally_at, index, 0);
    }
    let (mut total, mut lives, mut ended, mut waited, mut still, mut sleepers) = (0u64, 0u64, 0u64, 0u64, 0u64, 1u64);
    let (from, start, mut last, mut throughout) = (clock(), answered(), answered(), true);
    while total < calls {
        set_word(tally_at, 0, 0);
        set_word(tally_at, 1, seed + lives);
        lives += 1;
        // Cleared for every label, so that it can make units with labels of their own.
        let unit = unit::create_unit(&CreateUnit {
            image: first::IMAGE, quota: 4 << 20, share: 30, lineage: 0, lineage_length: 0, name_lineage: abi::NO_HANDLE,
            labels: 0, label_count: 0, clearance: 0, clearance_count: abi::EVERY_LABEL, fault: abi::NO_HANDLE,
            pass: pass.as_ptr() as u64, pass_count: SEEDED,
        })
        .unwrap();
        let (mut seen, mut since, mut idle) = (0, clock(), 0);
        loop {
            unit::yield_now();
            let count = word(tally_at, 0);
            let Ok(now) = facts(unit) else {
                ended += 1;
                break;
            };
            if count != seen {
                (seen, since, idle) = (count, clock(), 0);
                continue;
            }
            // Its three threads all wait, twice over: no one is left to wake any of them.
            idle += u64::from(now.waiting >= 3);
            if idle >= 2 {
                waited += 1;
                break;
            }
            if clock() - since > 5 * rate {
                still += 1;
                break;
            }
        }
        let _ = (unit::end(unit), unit::drop_capability(unit));
        let made = word(tally_at, 0);
        if (total + made) / 25_000 != total / 25_000 {
            throughout &= answered() > last;
            last = answered();
        }
        total += made;
        // The unit it could end, if it did.
        if facts(sleeper).is_err() {
            let _ = unit::drop_capability(sleeper);
            sleeper = waits(nowhere);
            pass[held::UNIT as usize].handle = sleeper;
            sleepers += 1;
        }
    }
    let milliseconds = (clock() - from) / rate;
    let made = |number: u64| word(tally_at, held::CALLS + number);
    let (mut least, mut most) = (u64::MAX, 0);
    for number in 0..=abi::call::LAST {
        least = least.min(made(number));
        most = most.max(made(number));
    }
    let came = |status: u64| word(tally_at, held::STATUSES + status);
    let good = least > 0 && came(8) == 0 && throughout && word(bystander_at, 1) == 0;
    all &= good;
    println!(
        "smoke: area 1.7: {total} seeded system calls from seed {seed:#x}, by {lives} units in {milliseconds} ms: {ended} ended or faulted, {waited} waited for ever, {still} stood still; {sleepers} units for them to end"
    );
    println!(
        "smoke: area 1.7: each call made between {least} and {most} times, exit {}, no call {}; came back: success {}, no-capability {}, no-right {}, over-quota {}, too-large {}, ended {}, not-cleared {}, bad-argument {}, anything else {}",
        made(abi::call::EXIT), made(abi::call::LAST + 1),
        came(0), came(1), came(2), came(3), came(4), came(5), came(6), came(7), came(8)
    );
    let mut line = unit::Line::new();
    {
        use core::fmt::Write as _;
        let _ = write!(line, "smoke: area 1.7: made and succeeded, by the number of the call:");
        for number in 1..=abi::call::LAST {
            let _ = write!(line, " {number}: {}/{}", made(number), word(tally_at, held::SUCCESSES + number));
        }
        let _ = writeln!(line);
    }
    line.flush();
    println!(
        "smoke: area 1.7: the bystander had {} calls answered meanwhile, {} not, more at each 25,000: {throughout}; as expected: {good}",
        answered() - start,
        word(bystander_at, 1)
    );
    for unit in [bystander, echo, sleeper] {
        let _ = (unit::end(unit), unit::drop_capability(unit));
    }
    for handle in [mute, quiet, object, echoes] {
        let _ = unit::drop_capability(handle);
    }

    // FS-47: an address that is not the caller's, as each argument that is one, and in each
    // structure that names one: refused `bad-argument`. With the console: nothing is written.
    let end_of_page = PAGES + 3 * abi::PAGE - 8;
    // SAFETY: the last eight bytes of the three pages mapped above.
    unsafe { write_volatile(end_of_page as *mut [u8; 8], *b"\nUNSEEN\n") };
    let endpoint = unit::create_endpoint(first::SELF).unwrap();
    let image = Pass { handle: first::IMAGE, rights: right::READ };
    let refused = |status: u64| status == abi::Refusal::BadArgument as u64;
    let mut wrong = 0;
    for address in [0, UNMAPPED, KERNEL, PHYSICAL, abi::USER_END - 4, 0x8000_0000_0000, u64::MAX - 3, end_of_page + 4, PAGES - 4] {
        let direct = [
            unit::raw(abi::call::WRITE_CONSOLE, first::CONSOLE, address, 8, 0, 0, 0).0,
            unit::raw(abi::call::STAMP, address, 0, 0, 0, 0, 0).0,
            unit::raw(abi::call::CALL, endpoint, address, 0, 0, 0, 0).0,
            unit::raw(abi::call::RECEIVE, endpoint, address, 0, 0, 0, 0).0,
            unit::raw(abi::call::CREATE_UNIT, address, 0, 0, 0, 0, 0).0,
            unit::raw(abi::call::READ_UNIT, first::SELF, address, 80, 0, 0, 0).0,
        ];
        let bytes = call_with(Message { bytes: address, length: 8, ..NOTHING }, NOWHERE);
        let handles = call_with(Message { capabilities: address, capability_count: 1, ..NOTHING }, NOWHERE);
        let unit = CreateUnit {
            image: first::IMAGE, quota: 1 << 20, share: 1, lineage: 0, lineage_length: 0, name_lineage: abi::NO_HANDLE,
            labels: 0, label_count: 0, clearance: 0, clearance_count: 0, fault: abi::NO_HANDLE,
            pass: &raw const image as u64, pass_count: 1,
        };
        let within = [
            unit::raw(abi::call::CALL, endpoint, &raw const bytes as u64, 0, 0, 0, 0).0,
            unit::raw(abi::call::CALL, endpoint, &raw const handles as u64, 0, 0, 0, 0).0,
            unit::create_unit(&CreateUnit { pass: address, ..unit }).err().map_or(0, |refusal| refusal as u64),
            unit::create_unit(&CreateUnit { lineage: address, lineage_length: 8, name_lineage: first::NAME_LINEAGE, ..unit })
                .err()
                .map_or(0, |refusal| refusal as u64),
            unit::create_unit(&CreateUnit { labels: address, label_count: 1, ..unit }).err().map_or(0, |refusal| refusal as u64),
            unit::create_unit(&CreateUnit { clearance: address, clearance_count: 1, ..unit }).err().map_or(0, |refusal| refusal as u64),
        ];
        for (index, status) in direct.into_iter().chain(within).enumerate() {
            if !refused(status) {
                wrong += 1;
                println!("smoke: area 1.7: the address {address:#x}, way {index}: status {status}, NOT bad-argument");
            }
        }
    }
    // Sixteen bytes of which the first eight are this unit's: none of them is written.
    let half = unit::raw(abi::call::WRITE_CONSOLE, first::CONSOLE, end_of_page, 16, 0, 0, 0).0;
    let nothing = unit::raw(abi::call::WRITE_CONSOLE, first::CONSOLE, UNMAPPED, 0, 0, 0, 0).0;
    all &= wrong == 0 && refused(half);
    println!(
        "smoke: area 1.7: nine addresses that are not this unit's to read, each passed twelve ways: {wrong} not refused bad-argument; write-console of no bytes at such an address: status {nothing}"
    );
    let _ = unit::drop_capability(endpoint);

    // FS-47: a delivery is made whole or not at all. A unit labelled 78 waits in a call with
    // 8 bytes and a capability; this unit receives four times with one of the places the
    // delivery writes to mapped read only, and then with none.
    const READ_ONLY: u64 = PAGES + 0x18_0000;
    const MARK: u64 = 0x5555_AAAA_5555_AAAA;
    let reads = unit::derive(shared, right::READ | right::MAP).unwrap();
    unit::map(reads, READ_ONLY, right::READ).unwrap();
    let calls = unit::create_endpoint(first::SELF).unwrap();
    let label = [78u64];
    let mut pass = [image; CALLS_ONCE as usize];
    pass[0] = Pass { handle: calls, rights: right::CALL };
    let caller = unit::create_unit(&CreateUnit {
        image: first::IMAGE, quota: 1 << 20, share: 1, lineage: 0, lineage_length: 0, name_lineage: abi::NO_HANDLE,
        labels: label.as_ptr() as u64, label_count: 1, clearance: label.as_ptr() as u64, clearance_count: 1,
        fault: abi::NO_HANDLE, pass: pass.as_ptr() as u64, pass_count: CALLS_ONCE,
    })
    .unwrap();
    let from = clock();
    while facts(caller).map_or(0, |facts| facts.waiting) == 0 && clock() - from < 1000 * rate {
        unit::yield_now();
    }
    let slot = free_slot();
    let mut whole = true;
    let places = ["its Receive structure", "its buffer for the bytes", "its buffer for the capabilities", "the place for the labels"];
    for (row, place) in places.into_iter().enumerate() {
        for index in 0..512 {
            set_word(at, index, MARK);
        }
        let (mut bytes, mut handles, mut labels) = ([MARK; 2], [MARK; 2], [MARK; 4]);
        let mut receive = Receive {
            buffer: Buffer {
                bytes: if row == 1 { READ_ONLY + 1024 } else { bytes.as_mut_ptr() as u64 },
                most_bytes: 16,
                capabilities: if row == 2 { READ_ONLY + 2048 } else { handles.as_mut_ptr() as u64 },
                most_capabilities: 2,
            },
            length: MARK,
            capability_count: MARK,
            reply: MARK,
            stamp: Stamp {
                unit: MARK,
                labels_to: if row == 3 { READ_ONLY + 3072 } else { labels.as_mut_ptr() as u64 },
                labels_most: 4,
                ..Stamp::empty()
            },
        };
        // The structure itself in the page that is read only where the kernel is told of it.
        let receive_at = if row == 0 {
            // SAFETY: the page at `at` is mapped writable, and a `Receive` fits in it.
            unsafe { write_volatile(at as *mut Receive, receive) };
            READ_ONLY
        } else {
            &raw mut receive as u64
        };
        let status = unit::raw(abi::call::RECEIVE, calls, receive_at, 0, 0, 0, 0).0;
        // SAFETY: as above.
        let written = if row == 0 { unsafe { read_volatile(at as *const Receive) } } else { receive };
        let first_words = if row == 0 { size_of::<Receive>() as u64 / 8 } else { 0 };
        let untouched = (first_words..512).all(|index| word(at, index) == MARK)
            && bytes == [MARK; 2]
            && handles == [MARK; 2]
            && labels == [MARK; 4]
            && (written.length, written.capability_count, written.reply, written.stamp.unit) == (MARK, MARK, MARK, MARK);
        let as_before = free_slot() == slot && unit::stamp().is_ok_and(|stamp| stamp.labels == 0) && facts(caller).is_ok_and(|facts| facts.waiting == 1);
        if !(refused(status) && untouched && as_before) {
            whole = false;
            println!("smoke: area 1.7: a receive with {place} read only: status {status}, nothing written: {untouched}, table, labels and caller as before: {as_before}");
        }
    }
    let (mut bytes, mut handles, mut labels) = ([0u8; 16], [0u64; 2], [0u64; 4]);
    let mut receive = receive_with(Buffer { bytes: bytes.as_mut_ptr() as u64, most_bytes: 16, capabilities: handles.as_mut_ptr() as u64, most_capabilities: 2 });
    receive.stamp = unit::asking(&mut labels);
    let received = unit::receive(calls, &mut receive);
    let delivered = received.is_ok()
        && bytes[..8] == *b"whole 78"
        && (receive.length, receive.capability_count, receive.stamp.labels, labels[0]) == (8, 1, 1, 78)
        && holds(handles[0]).is_ok()
        && unit::reply(receive.reply, &NOTHING).is_ok();
    let _ = (unit::drop_capability(handles[0]), unit::declassify(first::DECLASSIFY, 78));
    let _ = (unit::end(caller), unit::drop_capability(caller));
    whole &= delivered && unit::stamp().is_ok_and(|stamp| stamp.labels == 0);

    // The same for a reply: a thread of this unit calls with its `Call` structure read only;
    // the reply is spent, its call is refused, and nothing of the reply is in its buffer.
    let mut answer = [MARK; 2];
    let call = call_with(NOTHING, Buffer { bytes: answer.as_mut_ptr() as u64, most_bytes: 16, ..NOWHERE });
    // SAFETY: the page at `at` is mapped writable, and a `Call` fits in it.
    unsafe { write_volatile(at as *mut Call, call) };
    let mut replied = STARTED.load(Relaxed) >= 2;
    if replied {
        set(0, abi::call::CALL, calls, READ_ONLY);
        let mut receive = receive_with(NOWHERE);
        let text = *b"a reply.";
        replied = unit::receive(calls, &mut receive).is_ok()
            && unit::reply(receive.reply, &Message { bytes: text.as_ptr() as u64, length: 8, ..NOTHING }).is_ok()
            && crate::result(0) == Some(abi::Refusal::BadArgument)
            && answer == [MARK; 2];
    }
    whole &= replied;
    all &= whole;
    println!(
        "smoke: area 1.7: a delivery whole or not at all: four receives with a place read only refused with nothing changed, then {received:?} with all of it: {delivered}; a reply to a caller whose structure is read only: {replied}; as expected: {whole}"
    );
    let _ = (unit::drop_capability(reads), unit::drop_capability(calls));

    // FS-53, here for FS-47: a unit that sets the alignment-check flag does not have the
    // kernel run with it. Asked through the seam; a kernel without seams cannot say.
    let _ = unit::test_seam_value(witness, abi::seam::ALIGNMENT_CHECK);
    let flagged = create_role(FLAGGED, &[], 10, 1 << 20, abi::NO_HANDLE).unwrap();
    let from = clock();
    while facts(flagged).is_ok() && clock() - from < 3000 * rate {
        unit::yield_now();
    }
    let seen = unit::test_seam_value(witness, abi::seam::ALIGNMENT_CHECK);
    let good = facts(flagged).is_err() && matches!(seen, Ok(0) | Err(abi::Refusal::BadArgument));
    all &= good;
    println!("smoke: area 1.7: a unit set the alignment-check flag, was interrupted, called and faulted: the kernel ran with the flag set: {seen:?} (0 is never); as expected: {good}");
    let _ = unit::drop_capability(flagged);

    // FS-48: the unit without the right to write the console makes every call with its bytes.
    let mute = unit::derive(first::CONSOLE, 0).unwrap();
    let unheard = create_role(UNHEARD, &[Pass { handle: mute, rights: 0 }, itself], 10, 1 << 20, abi::NO_HANDLE).unwrap();
    let from = clock();
    while facts(unheard).is_ok() && clock() - from < 2000 * rate {
        unit::yield_now();
    }
    let done = facts(unheard).is_err();
    all &= done;
    println!("smoke: area 1.7: from a; the unit without the console's right made every call with its bytes and ended: {done}");
    let _ = (unit::end(unheard), unit::drop_capability(unheard), unit::drop_capability(mute));

    let held = facts(first::SELF).unwrap().held;
    let exact = exact_before && charged(witness, &mut asked);
    all &= held == before && exact;
    println!("smoke: area 1.7: held as before: {} ({} KiB, {} KiB before), every page in use charged: {exact}", held == before, held >> 10, before >> 10);
    let _ = (unit::end(witness), unit::drop_capability(witness));
    for handle in [told, nowhere, memory, shared, counted, tally] {
        let _ = unit::drop_capability(handle);
    }
    println!("smoke: area 1.7: every check as expected: {all}");
}

/// The cases that stop the kernel (FS-49), one for each build of this unit with
/// `DROMOS_PANIC` set: a unit counts, this unit says its count every 20 ms, and then asks
/// the kernel, through a test seam, to panic, to fault in its own code or to outgrow its
/// stack; or goes on saying the count until the machine fails from outside. The kernel's
/// panic must be the last line there is.
fn stops_the_kernel(case: &str) -> ! {
    const PAGE: u64 = 0x4800_0000;
    let rate = cycles_per_millisecond();
    let shared = unit::create_memory(first::SELF, 1).unwrap();
    unit::map(shared, PAGE, RW).unwrap();
    let told = unit::create_endpoint(first::SELF).unwrap();
    let passes = [Pass { handle: shared, rights: RW | right::MAP }, Pass { handle: abi::ITSELF, rights: right::READ | right::CREATE }];
    let unit = create_role(COUNTS, &passes, 10, 1 << 20, told).unwrap();
    let says = |rounds: u64| {
        for _ in 0..rounds {
            spin_for(rate, 20);
            println!("smoke: panic case {case}: a counts: {}", word(PAGE, 0));
        }
    };
    while word(PAGE, 0) == 0 {
        unit::yield_now();
    }
    says(5);
    let result = match case {
        // `twice`: the kernel was told on its command line to panic inside its panic.
        "seam" | "twice" => unit::test_seam(unit, abi::seam::PANIC),
        "fault" => unit::test_seam(unit, abi::seam::KERNEL_FAULT),
        "double" => unit::test_seam(unit, abi::seam::DOUBLE_FAULT),
        // The kernel is asked to run and to read this unit's memory (FS-53), and for a
        // mistake of its own that its build must stop (FS-59).
        "jump" => unit::test_seam_with(unit, abi::seam::JUMP_TO_UNIT, in_kernel as *const () as u64).map(|_| ()),
        "read" => unit::test_seam_with(unit, abi::seam::READ_UNIT_MEMORY, NOT_THE_KERNELS.as_ptr() as u64).map(|_| ()),
        "overflow" => unit::test_seam(unit, abi::seam::OVERFLOW),
        "index" => unit::test_seam(unit, abi::seam::INDEX),
        _ => {
            println!("smoke: panic case {case}: waiting for the machine to fail");
            loop {
                says(1);
            }
        }
    };
    println!("smoke: panic case {case}: THE KERNEL WENT ON: test-seam {result:?}");
    loop {
        says(1);
    }
}

#[unsafe(no_mangle)]
fn main(capabilities: u64) {
    let id = unit::stamp().map_or(0, |stamp| stamp.unit);
    match (id, capabilities) {
        (1, _) => parent(capabilities),
        (_, 1) => bare(),
        (_, 4) => child(),
        (_, 9) => caller(),
        (_, 13) => server(false),
        (_, 14) => server(true),
        (_, SPINNER) => loop {
            core::hint::spin_loop();
        },
        (_, CHURNER) => churner(),
        (_, TAKER..=LAST_TAKER) => taker(capabilities - TAKER),
        (_, ACTOR) => actor(),
        (_, COUNTS) => counts(),
        (_, BYSTANDER) => bystander(),
        (_, ECHO) => echo(),
        (_, SEEDED) => seeded(),
        (_, UNHEARD) => unheard(),
        (_, STEPPER) => stepper(),
        (_, CALLS_ONCE) => calls_once(),
        (_, FLAGGED) => flagged(),
        (_, SLEEPER) => {
            let _ = unit::receive(0, &mut receive_with(NOWHERE));
        }
        (_, WAITERS) => waiters(),
        (_, BREEDER) => breeder(),
        (_, LEAVER) => leaver(),
        // SAFETY: none: each is a fault the kernel must answer (FS-52): a write to the
        // unit's own code, and a jump into its own data.
        (_, WRITES_CODE) => unsafe { write_volatile(security as *const () as *mut u8, 0) },
        (_, RUNS_DATA) => unsafe { core::mem::transmute::<*const u8, extern "C" fn()>(NOT_THE_KERNELS.as_ptr())() },
        (_, HOG) => hog(),
        (_, WRITER_A) => writer(b'a'),
        (_, WRITER_B) => writer(b'b'),
        (_, PORT_EXIT..=PORT_SERIAL) => port(capabilities),
        (_, FILLS_A) => fills(0xA1A1_A1A1_A1A1_A1A1, 0x1B),
        (_, FILLS_B) => fills(0xB2B2_B2B2_B2B2_B2B2, 0),
        (_, ENDER) => {
            let _ = unit::end(0);
            loop {
                unit::yield_now();
            }
        }
        (_, KEEPER) => {
            if let Ok(memory) = unit::create_memory(0, 1024) {
                let _ = unit::map(memory, 0x1_0000_0000, RW);
            }
            loop {
                unit::yield_now();
            }
        }
        (_, HOLDER) => loop {
            unit::yield_now();
        },
        _ => faulter(capabilities),
    }
}

/// Area 1.8's units, by the number of capabilities each is passed: one whose 1,000 threads
/// wait on an endpoint; one that creates 1,000 units of the least image; one that takes
/// 64 MiB and ends itself; two that break their own image's rights; one with as many
/// threads that spin as its quota holds; two that write lines to the console; three that
/// touch an I/O port; two that fill registers with a pattern; and one that only holds 1,000
/// capabilities and waits.
const WAITERS: u64 = 40;
const BREEDER: u64 = 41;
const LEAVER: u64 = 42;
const WRITES_CODE: u64 = 43;
const RUNS_DATA: u64 = 44;
const HOG: u64 = 45;
const WRITER_A: u64 = 46;
const WRITER_B: u64 = 47;
const PORT_EXIT: u64 = 48;
const PORT_READ: u64 = 49;
const PORT_SERIAL: u64 = 50;
const FILLS_A: u64 = 51;
const FILLS_B: u64 = 52;
/// One that ends the unit at its handle 0, and one that takes 4 MiB and keeps them.
const ENDER: u64 = 54;
const KEEPER: u64 = 55;
const HOLDER: u64 = 1000;

const MANY_WAIT: u64 = 1000;
const WAIT_STACKS: u64 = 0x6000_0000;
const IMAGE_AT: u64 = 0x7000_0000;
const LEAST_QUOTA: u64 = 40 * abi::PAGE;

// A thread that uses no stack: it waits in a `receive` on its unit's handle 1, with a
// `Receive` of zeros that it only needs to read, and when that returns it spins for ever.
core::arch::global_asm!(
    ".section .rodata",
    "smoke_zeros: .zero 256",
    ".section .text",
    ".global smoke_spinner",
    "smoke_spinner:",
    "mov eax, 11",
    "mov edi, 1",
    "lea rsi, [rip + smoke_zeros]",
    "syscall",
    "2: jmp 2b",
);

unsafe extern "C" {
    safe fn smoke_spinner() -> !;
}

/// A unit of this image passed `count` capabilities, the first of them these: as
/// `create_role`, for the roles of area 1.8.
fn create_part(count: u64, first: &[Pass], share: u64, quota: u64, fault: u64) -> Result<u64, abi::Refusal> {
    let mut pass = [Pass { handle: first::IMAGE, rights: right::READ }; 64];
    pass[..first.len()].copy_from_slice(first);
    create_as(first::IMAGE, &pass[..count as usize], quota, share, fault)
}

/// Waits on its handle 1 until that is refused, then on its handle 2, then only gives the
/// processor up.
extern "C" fn waits() -> ! {
    let _ = unit::receive(1, &mut receive_with(NOWHERE));
    while unit::receive(2, &mut receive_with(NOWHERE)).is_ok() {}
    loop {
        unit::yield_now();
    }
}

/// Starts 1,000 threads that wait on its handle 1, and tells its creator on its handle 3
/// when all of them wait. Its handle 0 is itself.
fn waiters() {
    let stacks = unit::create_memory(0, MANY_WAIT * 2).unwrap();
    unit::map(stacks, WAIT_STACKS, RW).unwrap();
    for index in 1..=MANY_WAIT {
        unit::start_thread(0, waits, WAIT_STACKS + index * 2 * abi::PAGE).unwrap();
    }
    while unit::read_unit(0, &mut []).map_or(0, |facts| facts.waiting) < MANY_WAIT {
        unit::yield_now();
    }
    let _ = send_on(3, 0, &[]);
    loop {
        unit::yield_now();
    }
}

/// Creates 1,000 units from the image at its handle 1, each of the least quota and with no
/// share, and tells its creator on its handle 2 how many. Its handle 0 is itself.
fn breeder() {
    // Its table has room for 1,000 more once what only says which unit it is has gone.
    for handle in 3..BREEDER {
        let _ = unit::drop_capability(handle);
    }
    let mut made = 0u64;
    while made < 1000 && create_as(1, &[], LEAST_QUOTA, 0, abi::NO_HANDLE).is_ok() {
        made += 1;
    }
    let said = made.to_le_bytes();
    let _ = unit::call(2, &mut call_with(Message { bytes: said.as_ptr() as u64, length: 8, ..NOTHING }, NOWHERE));
    loop {
        unit::yield_now();
    }
}

/// Starts threads until its quota is spent, each of which waits on its handle 1 and spins
/// once that is destroyed, and tells its creator on its handle 2. Its handle 0 is itself.
fn hog() {
    while unit::start_thread(0, smoke_spinner, abi::STACK_TOP).is_ok() {}
    let _ = send_on(2, 0, &[]);
    loop {
        unit::yield_now();
    }
}

/// Writes 40 lines of 200 bytes to the console at its handle 0, each in one call.
fn writer(who: u8) {
    let mut line = [who; 200];
    line[..28].copy_from_slice(b"smoke: area 1.8: console :: ");
    line[25] = who;
    line[199] = b'\n';
    for _ in 0..40 {
        let _ = unit::write_console(0, &line);
    }
}

/// Fills registers with a pattern, gives the processor up, and looks at them again, 20,000
/// times (FS-54); the segment registers a unit can load too. It counts in the page at its
/// handle 0 what did not come back as it was left, or came back as an address of the kernel.
fn fills(pattern: u64, selector: u16) {
    let _ = unit::map(0, SHARED, RW);
    let mut wrong = 0u64;
    for _ in 0..20_000 {
        let (rbx, r12, r13, r14, r15, vector, rcx, r11): (u64, u64, u64, u64, u64, u64, u64, u64);
        let (es, fs, gs): (u16, u16, u16);
        // SAFETY: loads registers this block names, makes the system call `yield`, and reads
        // them back; %rbx, which the compiler keeps, is saved around it. The selector is the
        // unit's own data segment or none, which a unit may load.
        unsafe {
            core::arch::asm!(
                "push rbx", "mov rbx, {pattern}", "movq xmm15, {pattern}",
                "mov es, {selector:x}", "mov fs, {selector:x}", "mov gs, {selector:x}",
                "mov eax, 1", "syscall",
                "mov {rbx}, rbx", "pop rbx", "movq {vector}, xmm15",
                "mov {es:x}, es", "mov {fs:x}, fs", "mov {gs:x}, gs",
                pattern = in(reg) pattern, selector = in(reg) selector,
                rbx = out(reg) rbx, vector = out(reg) vector, es = out(reg) es, fs = out(reg) fs, gs = out(reg) gs,
                inout("r12") pattern => r12, inout("r13") pattern => r13,
                inout("r14") pattern => r14, inout("r15") pattern => r15,
                out("rax") _, out("rdx") _, out("rcx") rcx, out("r11") r11, out("xmm15") _,
            );
        }
        let kept = [rbx, r12, r13, r14, r15, vector].iter().all(|&value| value == pattern);
        let own = [es, fs, gs].iter().all(|&value| value == selector);
        let kernel = rcx >> 47 != 0 || r11 >> 47 != 0;
        wrong += u64::from(!kept || !own || kernel);
    }
    set_word(SHARED, 0, wrong);
    set_word(SHARED, 1, 1);
}

/// Touches an I/O port (FS-55): QEMU's exit device, the keyboard's, the serial port's.
fn port(which: u64) {
    // SAFETY: none: each is the fault the kernel must answer.
    unsafe {
        match which {
            PORT_EXIT => core::arch::asm!("out dx, al", in("dx") 0xF4u16, in("al") 0x10u8),
            PORT_READ => core::arch::asm!("in al, dx", in("dx") 0x60u16, out("al") _),
            _ => core::arch::asm!("out dx, al", in("dx") 0x3F8u16, in("al") b'!'),
        }
    }
}

/// What would run in the kernel if it jumped to a unit's memory: it would end the machine
/// as if every test had passed, and the boot test would miss the panic.
extern "C" fn in_kernel() {
    // SAFETY: none: in a unit this faults, and it is never called in one.
    unsafe { core::arch::asm!("out dx, al", in("dx") 0xF4u16, in("al") 0x10u8) };
}

static NOT_THE_KERNELS: [u8; 16] = *b"UNSEEN BY KERNEL";

/// Makes a memory object hold the least image there is: a header, one segment that is the
/// whole file and may be executed, and in it a loop that gives the processor up. The object
/// has `pages` pages and stays mapped at `IMAGE_AT`.
fn least_image(pages: u64) -> u64 {
    let image = unit::create_memory(first::SELF, pages).unwrap();
    unit::map(image, IMAGE_AT, RW).unwrap();
    let put = |at: u64, bytes: &[u8]| {
        for (index, byte) in bytes.iter().enumerate() {
            // SAFETY: the object is mapped writable at IMAGE_AT, and `at` is within its first page.
            unsafe { write_volatile((IMAGE_AT + at + index as u64) as *mut u8, *byte) };
        }
    };
    put(0, &[0x7F, b'E', b'L', b'F', 2, 1, 1]);
    put(16, &2u16.to_le_bytes());
    put(18, &0x3Eu16.to_le_bytes());
    put(24, &0x20_0078u64.to_le_bytes());
    put(32, &64u64.to_le_bytes());
    put(54, &56u16.to_le_bytes());
    put(56, &1u16.to_le_bytes());
    put(64, &1u32.to_le_bytes());
    put(68, &5u32.to_le_bytes());
    put(64 + 16, &0x20_0000u64.to_le_bytes());
    put(64 + 32, &(pages * abi::PAGE).to_le_bytes());
    put(64 + 40, &(pages * abi::PAGE).to_le_bytes());
    // mov eax, 1; syscall; jmp back.
    put(0x78, &[0xB8, 1, 0, 0, 0, 0x0F, 0x05, 0xEB, 0xF7]);
    image
}

/// What the first unit measures a call with: the kernel's own longest stretch away, asked
/// through the seam (FS-56), and the caller's processor time.
struct Away {
    witness: u64,
    seams: bool,
    below: bool,
    worst: u64,
}

impl Away {
    fn asked(&self) -> u64 {
        unit::test_seam_with(self.witness, abi::seam::LONGEST_AWAY, 0).unwrap_or(0)
    }

    /// Makes a call: what it returned, the longest the kernel was away meanwhile, and what
    /// it took of this unit's time, both in microseconds.
    fn run<R>(&self, call: impl FnOnce() -> R) -> (R, u64, u64) {
        let used = || unit::read_unit(first::SELF, &mut []).map_or(0, |facts| facts.used_nanoseconds);
        self.asked();
        let before = used();
        let result = call();
        let took = used() - before;
        (result, self.asked() / 1000, took / 1000)
    }

    /// Says what a case came to, made more than once. The kernel's own time repeats from
    /// one making to the next; a stretch in which the machine below this one was away does
    /// not. So the least of the longest stretches is the kernel's, and is what is judged.
    fn say(&mut self, what: &str, made: &[(u64, u64)]) {
        let least = made.iter().map(|made| made.0).min().unwrap_or(0);
        let most = made.iter().map(|made| made.0).max().unwrap_or(0);
        let took = made.iter().map(|made| made.1).max().unwrap_or(0);
        self.worst = self.worst.max(least);
        self.below &= least < 2000;
        if self.seams {
            println!(
                "smoke: area 1.8: {what}: {} time(s), at most {took} us of this unit's time; the kernel away at most {least} us at the least, {most} us at the most: below 2 ms: {}",
                made.len(),
                least < 2000
            );
        } else {
            println!("smoke: area 1.8: {what}: {} time(s), at most {took} us of this unit's time", made.len());
        }
    }
}

/// A thousand passes of one capability, kept outside the stack, which is not that large.
fn thousand(handle: u64, rights: u64) -> &'static [Pass] {
    static mut PASSES: [Pass; 1000] = [Pass { handle: 0, rights: 0 }; 1000];
    // SAFETY: the first unit's first thread alone uses it, one call at a time.
    unsafe {
        let passes = &mut *(&raw mut PASSES);
        passes.fill(Pass { handle, rights });
        passes
    }
}

/// Receives the fault of a unit made to fault: its kind and address.
fn fault_of(told: u64, unit: Result<u64, abi::Refusal>) -> (u64, u64) {
    let (result, _, fault) = receive_fault(told, 24);
    let ended = unit.and_then(unit::end);
    if result.is_ok() && ended.is_ok() { (fault.kind, fault.address) } else { (0, 0) }
}

/// Notes a check of area 1.8 that did not hold, and says where it is.
macro_rules! check {
    ($expected:ident, $held:expr) => {
        if !($held) {
            $expected = false;
            println!("smoke: area 1.8: NOT as expected, at line {}", line!());
        }
    };
}

/// Area 1.8: what a hostile unit cannot do. Pages are never both writable and executable
/// (FS-52); every register is the thread's own (FS-54); an I/O port faults (FS-55); the
/// kernel is never away for long, whatever it is asked (FS-56); and a damaged image is
/// refused (FS-58). What stops the kernel (FS-53, FS-59) is in `stops_the_kernel`.
fn security() {
    let mut expected = true;
    let mut asked = 0;
    let rate = cycles_per_millisecond();
    let told = unit::create_endpoint(first::SELF).unwrap();
    let itself = Pass { handle: abi::ITSELF, rights: right::READ | right::CREATE };
    let tells = Pass { handle: told, rights: right::CALL };
    let console = Pass { handle: first::CONSOLE, rights: right::WRITE };
    let before = unit::read_unit(first::SELF, &mut []).unwrap();

    // FS-52: no mapping is asked for but to read, or to read and write; a unit's code is not
    // to be written, and its data not to be run.
    let memory = unit::create_memory(first::SELF, 1).unwrap();
    let asks: [Option<abi::Refusal>; 3] = [right::READ | right::WRITE | right::MAP, right::WRITE, right::MAP]
        .map(|rights| unit::map(memory, IMAGE_AT, rights).err());
    let _ = unit::drop_capability(memory);
    let wrote = fault_of(told, create_part(WRITES_CODE, &[], 5, 1 << 20, told));
    let ran = fault_of(told, create_part(RUNS_DATA, &[], 5, 1 << 20, told));
    let held = asks.iter().all(|refusal| *refusal == Some(abi::Refusal::BadArgument))
        && wrote == (abi::fault::MEMORY, security as *const () as u64)
        && ran.0 == abi::fault::MEMORY
        && ran.1 == &raw const NOT_THE_KERNELS as u64;
    check!(expected, held);
    println!(
        "smoke: area 1.8: map asking for more than read and write: {asks:?}; a unit writes its code: fault kind {} at {:#x}; runs its data: kind {} at {:#x}; as expected: {held}",
        wrote.0, wrote.1, ran.0, ran.1
    );

    // FS-55: a port is no unit's.
    let ports = [PORT_EXIT, PORT_READ, PORT_SERIAL].map(|which| fault_of(told, create_part(which, &[], 5, 1 << 20, told)).0);
    let held = ports == [abi::fault::INSTRUCTION; 3];
    check!(expected, held);
    println!("smoke: area 1.8: a unit writes the port the machine exits by, reads a port, writes the serial port: fault kinds {ports:?}; as expected: {held}");

    // FS-54: two units, each with its own pattern in its registers, give the processor to
    // each other 20,000 times; one loads its data segment into the segment registers too.
    let pages = [0x4810_0000u64, 0x4820_0000].map(|at| {
        let page = unit::create_memory(first::SELF, 1).unwrap();
        unit::map(page, at, RW).unwrap();
        (page, at)
    });
    let fillers = [(FILLS_A, 0), (FILLS_B, 1)].map(|(role, which): (u64, usize)| {
        create_part(role, &[Pass { handle: pages[which].0, rights: RW | right::MAP }], 20, 1 << 20, abi::NO_HANDLE)
    });
    while pages.iter().any(|page| word(page.1, 1) == 0) {
        unit::yield_now();
    }
    let wrong = pages.map(|page| word(page.1, 0));
    for (unit, page) in fillers.iter().zip(&pages) {
        // Each has ended itself when it has said what it saw.
        check!(expected, unit.is_ok_and(|unit| gone(unit) && unit::drop_capability(unit).is_ok()));
        let _ = unit::drop_capability(page.0);
    }
    check!(expected, wrong == [0, 0]);
    println!(
        "smoke: area 1.8: two units with 0xA1 and 0xB2 in their registers, 20,000 turns each: {} and {} turns in which a register was not the unit's own, or an address of the kernel; as expected: {}",
        wrong[0],
        wrong[1],
        wrong == [0, 0]
    );

    // FS-58: images made to deceive, and 2,000 copies of a good one with 1 to 16 bytes of
    // its headers changed: each is refused, or makes a unit that is then ended.
    let image = least_image(1);
    let made = |quota: u64| create_as(image, &[], quota, 0, abi::NO_HANDLE);
    let good = made(LEAST_QUOTA);
    check!(expected, good.and_then(unit::end).is_ok());
    let mut pristine = [0u8; 128];
    for (index, byte) in pristine.iter_mut().enumerate() {
        // SAFETY: the image is mapped at IMAGE_AT.
        *byte = unsafe { read_volatile((IMAGE_AT + index as u64) as *const u8) };
    }
    let restore = |changed: &[(u64, &[u8])]| {
        for (index, byte) in pristine.iter().enumerate() {
            // SAFETY: as above, and writable.
            unsafe { write_volatile((IMAGE_AT + index as u64) as *mut u8, *byte) };
        }
        for (at, bytes) in changed {
            for (index, byte) in bytes.iter().enumerate() {
                // SAFETY: as above.
                unsafe { write_volatile((IMAGE_AT + at + index as u64) as *mut u8, *byte) };
            }
        }
    };
    let kernels = 0xFFFF_FFFF_8010_0000u64.to_le_bytes();
    let (wraps, long, outside) = (u64::MAX.to_le_bytes(), 8192u64.to_le_bytes(), 0x30_0000u64.to_le_bytes());
    let deceits: [(&str, &[(u64, &[u8])]); 5] = [
        ("a segment in the kernel's half", &[(64 + 16, &kernels)]),
        ("a segment that wraps", &[(64 + 40, &wraps)]),
        ("a segment longer than the file", &[(64 + 32, &long), (64 + 40, &long)]),
        ("an entry outside every segment", &[(24, &outside)]),
        ("a segment writable and executable", &[(68, &[7])]),
    ];
    let mut refused = [None; 5];
    for (index, (_, changed)) in deceits.iter().enumerate() {
        restore(changed);
        refused[index] = made(LEAST_QUOTA).err();
    }
    let mut seeded = Seeded(0x58_5EED);
    let (mut refusals, mut units, mut other) = (0u64, 0u64, 0u64);
    for _ in 0..2000 {
        restore(&[]);
        for _ in 0..1 + seeded.below(16) {
            // SAFETY: as above.
            unsafe { write_volatile((IMAGE_AT + seeded.below(128)) as *mut u8, seeded.next() as u8) };
        }
        match made(LEAST_QUOTA) {
            Ok(unit) => units += u64::from(unit::end(unit).is_ok()),
            Err(abi::Refusal::BadArgument | abi::Refusal::TooLarge | abi::Refusal::OverQuota) => refusals += 1,
            Err(_) => other += 1,
        }
    }
    restore(&[]);
    let held = refused == [Some(abi::Refusal::BadArgument); 5] && other == 0 && refusals + units == 2000;
    check!(expected, held);
    println!(
        "smoke: area 1.8: images made to deceive ({}, {}, {}, {}, {}): {refused:?}; 2,000 damaged copies: {refusals} refused, {units} made a unit, {other} anything else; as expected: {held}",
        deceits[0].0, deceits[1].0, deceits[2].0, deceits[3].0, deceits[4].0
    );

    // FS-56. A unit to ask the kernel through, and what each long call does to the others.
    let witness = create_part(SLEEPER, &[tells], 0, 1 << 20, abi::NO_HANDLE).unwrap();
    let seams = unit::test_seam_with(witness, abi::seam::LONGEST_AWAY, 0).is_ok();
    let mut away = Away { witness, seams, below: true, worst: 0 };
    const WHOLE: u64 = 128 << 20;

    // A memory object of 128 MiB: created, mapped, unmapped and dropped.
    let mut made_memory = [[(0, 0); 3]; 4];
    for round in 0..3 {
        let (memory, kernel, took) = away.run(|| unit::create_memory(first::SELF, WHOLE / abi::PAGE));
        made_memory[0][round] = (kernel, took);
        let Ok(memory) = memory else {
            expected = false;
            continue;
        };
        let (mapped, kernel, took) = away.run(|| unit::map(memory, 0x1_0000_0000, RW));
        made_memory[1][round] = (kernel, took);
        // SAFETY: mapped just now, if `mapped` says so; else this unit faults, and the test fails.
        unsafe { write_volatile((0x1_0000_0000u64 + WHOLE - 8) as *mut u64, 56) };
        let (unmapped, kernel, took) = away.run(|| unit::unmap(memory, 0x1_0000_0000));
        made_memory[2][round] = (kernel, took);
        let (dropped, kernel, took) = away.run(|| unit::drop_capability(memory));
        made_memory[3][round] = (kernel, took);
        check!(expected, mapped.is_ok() && unmapped.is_ok() && dropped.is_ok());
    }
    for (what, made) in ["create-memory of 128 MiB", "map of 128 MiB", "unmap of 128 MiB", "drop of a memory object of 128 MiB"].iter().zip(&made_memory) {
        away.say(what, made);
    }

    // 10,000 capabilities derived from one, in ten units' tables: revoked, and dropped from
    // under them; a unit created with 1,000 capabilities, and ended with them.
    let endpoint = unit::create_endpoint(first::SELF).unwrap();
    let (mut creating, mut revoking, mut dropping, mut ending) = ([(0, 0); 30], [(0, 0); 2], [(0, 0); 1], [(0, 0); 30]);
    for round in 0..3 {
        let source = unit::derive(endpoint, right::CALL | right::RECEIVE).unwrap();
        let passes = thousand(source, right::CALL | right::RECEIVE);
        let mut holders = [0; 10];
        for (index, holder) in holders.iter_mut().enumerate() {
            let (unit, kernel, took) = away.run(|| create_as(first::IMAGE, passes, 2 << 20, 0, abi::NO_HANDLE));
            creating[round * 10 + index] = (kernel, took);
            check!(expected, unit.is_ok());
            *holder = unit.unwrap_or(abi::NO_HANDLE);
        }
        if round < 2 {
            let (revoked, kernel, took) = away.run(|| unit::revoke(source));
            revoking[round] = (kernel, took);
            check!(expected, revoked.is_ok() && unit::drop_capability(source).is_ok());
        } else {
            let (dropped, kernel, took) = away.run(|| unit::drop_capability(source));
            dropping[0] = (kernel, took);
            check!(expected, dropped.is_ok());
        }
        for (index, holder) in holders.iter().enumerate() {
            let (ended, kernel, took) = away.run(|| unit::end(*holder));
            ending[round * 10 + index] = (kernel, took);
            check!(expected, ended.is_ok());
        }
    }
    away.say("create-unit passing 1,000 capabilities", &creating);
    away.say("revoke of a capability with 10,000 derivations", &revoking);
    away.say("drop of a capability with 10,000 derivations", &dropping);
    away.say("end of a unit holding 1,000 capabilities", &ending);

    // A unit with 1,000 units below it, ended.
    let image_reads = Pass { handle: image, rights: right::READ };
    let mut ending = [(0, 0); 2];
    let mut bred = [0; 2];
    for round in 0..2 {
        let breeder = create_part(BREEDER, &[itself, image_reads, tells], 10, 1100 * LEAST_QUOTA, abi::NO_HANDLE).unwrap();
        let (result, receive, said) = receive_fault(told, 24);
        bred[round] = said.unit;
        check!(expected, result.is_ok() && unit::reply(receive.reply, &NOTHING).is_ok());
        let (ended, kernel, took) = away.run(|| unit::end(breeder));
        ending[round] = (kernel, took);
        check!(expected, ended.is_ok());
    }
    away.say("end of a unit with 1,000 units below it", &ending);

    // A unit from an image of 1 MiB, cleared for 1,024 labels named from the highest down,
    // holding 256 of them, and passed 1,000 capabilities; and its end.
    let _ = unit::unmap(image, IMAGE_AT);
    let large = least_image(256);
    let _ = unit::unmap(large, IMAGE_AT);
    static LABELS: [AtomicU64; 1024] = [const { AtomicU64::new(0) }; 1024];
    for (index, label) in LABELS.iter().enumerate() {
        label.store(5000 - index as u64, Relaxed);
    }
    let passes = thousand(endpoint, right::CALL);
    let (mut creating, mut ending) = ([(0, 0); 3], [(0, 0); 3]);
    for round in 0..3 {
        let (unit, kernel, took) = away.run(|| {
            unit::create_unit(&CreateUnit {
                image: large,
                quota: 4 << 20,
                share: 0,
                lineage: 0,
                lineage_length: 0,
                name_lineage: abi::NO_HANDLE,
                labels: LABELS.as_ptr() as u64,
                label_count: 256,
                clearance: LABELS.as_ptr() as u64,
                clearance_count: 1024,
                fault: abi::NO_HANDLE,
                pass: passes.as_ptr() as u64,
                pass_count: 1000,
            })
        });
        creating[round] = (kernel, took);
        let (ended, kernel, took) = away.run(|| unit.and_then(unit::end));
        ending[round] = (kernel, took);
        check!(expected, ended.is_ok());
    }
    away.say("create-unit from an image of 1 MiB, 1,024 labels of clearance, 1,000 capabilities", &creating);
    away.say("end of that unit", &ending);
    let _ = unit::drop_capability(large);

    // 1,000 threads that wait on an endpoint through a capability that is revoked: the
    // next call passes them over. Then they wait on a second endpoint, which is destroyed;
    // and their unit is ended.
    let first_endpoint = unit::create_endpoint(first::SELF).unwrap();
    let second_endpoint = unit::create_endpoint(first::SELF).unwrap();
    let passed = [first_endpoint, second_endpoint].map(|endpoint| unit::derive(endpoint, right::CALL | right::RECEIVE).unwrap());
    let both = passed.map(|handle| Pass { handle, rights: right::CALL | right::RECEIVE });
    let waiters = create_part(WAITERS, &[itself, both[0], both[1], tells], 20, 16 << 20, abi::NO_HANDLE).unwrap();
    check!(expected, serve(told));
    let all_wait = || {
        while unit::read_unit(waiters, &mut []).map_or(MANY_WAIT, |facts| facts.waiting) < MANY_WAIT {
            unit::yield_now();
        }
    };
    check!(expected, unit::revoke(passed[0]).is_ok());
    static mut PASSED_OVER: Call = Call {
        send: NOTHING,
        reply: NOWHERE,
        reply_length: 0,
        reply_capability_count: 0,
        stamp: Stamp::empty(),
    };
    let (served, kernel, took) = away.run(|| {
        set(0, abi::call::CALL, first_endpoint, &raw mut PASSED_OVER as u64);
        let served = serve(first_endpoint);
        served && result(0).is_none()
    });
    check!(expected, served);
    away.say("a call on an endpoint where 1,000 threads wait whose capability is gone", &[(kernel, took)]);
    all_wait();
    check!(expected, unit::revoke(passed[1]).is_ok() && unit::drop_capability(passed[1]).is_ok());
    let (dropped, kernel, took) = away.run(|| unit::drop_capability(second_endpoint));
    check!(expected, dropped.is_ok());
    away.say("drop of the last capability to receive from an endpoint 1,000 threads wait on", &[(kernel, took)]);
    let (ended, kernel, took) = away.run(|| unit::end(waiters));
    check!(expected, ended.is_ok());
    away.say("end of a unit with 1,001 threads and 8 MiB mapped", &[(kernel, took)]);
    for handle in passed.iter().chain([&first_endpoint]) {
        let _ = unit::drop_capability(*handle);
    }

    // A unit with as many threads as 64 MiB hold, all waiting on one endpoint: that is
    // destroyed, and they are all ready at once, in a unit with a share of 5, which is
    // mostly without budget. Whatever enters the kernel beside it finds its next thread
    // without looking through them.
    let gate = unit::create_endpoint(first::SELF).unwrap();
    let passed = unit::derive(gate, right::CALL | right::RECEIVE).unwrap();
    let waits_there = Pass { handle: passed, rights: right::CALL | right::RECEIVE };
    let hog = create_part(HOG, &[itself, waits_there, tells], 5, 64 << 20, abi::NO_HANDLE).unwrap();
    check!(expected, serve(told));
    let threads = unit::read_unit(hog, &mut []).map_or(0, |facts| facts.waiting);
    check!(expected, unit::revoke(passed).is_ok() && unit::drop_capability(passed).is_ok());
    let (dropped, kernel, took) = away.run(|| unit::drop_capability(gate));
    check!(expected, dropped.is_ok() && threads > 10_000);
    away.say("drop of the last capability to receive from an endpoint 16,000 threads wait on", &[(kernel, took)]);
    let mut beside = [(0, 0); 3];
    for made in &mut beside {
        let ((), kernel, took) = away.run(|| {
            for _ in 0..200 {
                unit::yield_now();
            }
        });
        *made = (kernel, took);
    }
    away.say("200 yields beside a unit with a share of 5 and 16,000 ready threads", &beside);
    let (ended, kernel, took) = away.run(|| unit::end(hog));
    check!(expected, ended.is_ok());
    away.say("end of that unit", &[(kernel, took)]);

    // A unit that takes 64 MiB, maps them and ends itself: it is taken apart at its own
    // turns, and its quota is back when it is.
    let mut leaving = [(0, 0); 2];
    for made in &mut leaving {
        let leaver = create_part(LEAVER, &[itself], 30, 80 << 20, abi::NO_HANDLE).unwrap();
        while unit::read_unit(leaver, &mut []).is_ok_and(|facts| facts.held < 64 << 20) {
            unit::yield_now();
        }
        let (left, kernel, took) = away.run(|| gone(leaver));
        *made = (kernel, took);
        check!(expected, left && unit::drop_capability(leaver).is_ok());
    }
    away.say("a unit holding 64 MiB ends itself, until it is taken apart", &leaving);

    // 4,096 bytes to the console in one call, twice; then two units write 40 lines each at
    // the same time, which the boot test reads: each line whole (FS-48).
    static TEXT: [u8; 4096] = {
        let mut text = [b'.'; 4096];
        let mut line = 0;
        while line < 32 {
            text[line * 128 + 127] = b'\n';
            line += 1;
        }
        text
    };
    let mut writing = [(0, 0); 2];
    for made in &mut writing {
        let (written, kernel, took) = away.run(|| unit::write_console(first::CONSOLE, &TEXT));
        *made = (kernel, took);
        check!(expected, written.is_ok());
    }
    away.say("write-console of 4,096 bytes", &writing);
    let writers = [WRITER_A, WRITER_B].map(|role| create_part(role, &[console], 20, 1 << 20, abi::NO_HANDLE).unwrap());
    for writer in writers {
        // Their 16,000 bytes take seconds on the serial port: as long a wait.
        check!(expected, (0..50).any(|_| gone(writer)) && unit::drop_capability(writer).is_ok());
    }

    // A capability moves in one step, so one with much derived from it does not move.
    let moved = unit::derive(endpoint, right::CALL).unwrap();
    let mut derived = [0; 65];
    for handle in &mut derived {
        *handle = unit::derive(moved, 0).unwrap();
    }
    static mut MOVES: [u64; 1] = [0];
    // SAFETY: this thread alone writes it, before the worker's call reads it.
    unsafe { (&raw mut MOVES).write([moved | abi::MOVE]) };
    static mut MOVING: Call = Call { send: NOTHING, reply: NOWHERE, reply_length: 0, reply_capability_count: 0, stamp: Stamp::empty() };
    // SAFETY: as above.
    unsafe {
        (&raw mut MOVING).write(call_with(Message { capabilities: &raw const MOVES as u64, capability_count: 1, ..NOTHING }, NOWHERE));
    }
    set(0, abi::call::CALL, endpoint, &raw mut MOVING as u64);
    let too_many = result(0);
    let _ = unit::drop_capability(derived[0]);
    set(0, abi::call::CALL, endpoint, &raw mut MOVING as u64);
    let mut handles = [0u64; 1];
    let mut receive = receive_with(Buffer { capabilities: handles.as_mut_ptr() as u64, most_capabilities: 1, ..NOWHERE });
    let received = unit::receive(endpoint, &mut receive).and_then(|()| unit::reply(receive.reply, &NOTHING));
    let fewer = result(0);
    let held = too_many == Some(abi::Refusal::TooLarge) && fewer.is_none() && received.is_ok() && unit::revoke(handles[0]).is_ok();
    check!(expected, held && unit::drop_capability(handles[0]).is_ok());
    println!("smoke: area 1.8: a capability with 65 derived from it, to be moved: {too_many:?}; with 64: {fewer:?}, received {received:?}; as expected: {held}");

    // A unit stopped is always taken apart (FS-56), by the kernel when no one is at it: a
    // unit holding 4 MiB is being ended by a unit that is itself ended in the middle. No
    // one ends it again, and its quota comes back all the same.
    let given = || unit::read_unit(first::SELF, &mut []).map_or(0, |facts| facts.given);
    let settled = given();
    let from = clock();
    let keeper = create_part(KEEPER, &[itself], 5, 8 << 20, abi::NO_HANDLE).unwrap();
    while unit::read_unit(keeper, &mut []).is_ok_and(|facts| facts.held < 4 << 20) {
        unit::yield_now();
    }
    let ender = create_part(ENDER, &[Pass { handle: keeper, rights: right::END }], 2, 1 << 20, abi::NO_HANDLE).unwrap();
    while unit::read_unit(keeper, &mut []).is_ok() {
        unit::yield_now();
    }
    let midway = given() > settled + (1 << 20);
    check!(expected, unit::end(ender).is_ok());
    let mut back = false;
    for _ in 0..20_000 {
        back = given() == settled;
        if back {
            break;
        }
        spin_for(rate, 1);
    }
    check!(expected, back && unit::drop_capability(keeper).is_ok());
    println!(
        "smoke: area 1.8: a unit of 4 MiB whose ender was ended in the middle (it was: {midway}) is taken apart by the kernel, its quota back: {back}, after {} ms",
        (clock() - from) / rate.max(1)
    );

    let exact = charged(witness, &mut asked);
    check!(expected, unit::end(witness).is_ok());
    for handle in [endpoint, told, image] {
        check!(expected, unit::drop_capability(handle).is_ok());
    }
    let after = unit::read_unit(first::SELF, &mut []).unwrap();
    // What it holds more is the page tables of what it mapped, which stay: 128 MiB take 66.
    let tables = (after.held.saturating_sub(before.held)) / abi::PAGE;
    let even = tables <= 80 && after.given == before.given && after.share == before.share && exact && bred == [1000, 1000];
    check!(expected, even);
    println!(
        "smoke: area 1.8: bred {} and {} units; given and share as before, {tables} page tables more held, every page in use charged: {even} ({} KiB, {} KiB before)",
        bred[0],
        bred[1],
        after.held >> 10,
        before.held >> 10
    );
    if seams {
        println!("smoke: area 1.8: the kernel was never away for 2 ms: {} (the longest, by the least of each case: {} us)", away.below, away.worst);
    }
    println!("smoke: area 1.8: every check as expected: {expected}");
}

/// Takes 64 MiB, maps them, and ends itself. Its handle 0 is itself.
fn leaver() {
    if let Ok(memory) = unit::create_memory(0, (64 << 20) / abi::PAGE) {
        let _ = unit::map(memory, 0x1_0000_0000, RW);
    }
}

/// A unit that faults; in which way, the number of capabilities it was passed says.
fn faulter(way: u64) {
    // SAFETY: none: each of these is a fault the kernel must answer (FS-45).
    unsafe {
        match way {
            6 => smoke_privileged(),
            7 => smoke_divide(),
            8 => core::mem::transmute::<u64, extern "C" fn() -> !>(KERNEL)(),
            10 => {
                read_volatile(PHYSICAL as *const u64);
            }
            11 => write_volatile(PHYSICAL as *mut u64, 0),
            // Waits for its creator's go, on its handle 0, then executes the kernel.
            12 => {
                let _ = send_on(0, 0, &[]);
                core::mem::transmute::<u64, extern "C" fn() -> !>(KERNEL)()
            }
            _ => {
                read_volatile(UNMAPPED as *const u64);
            }
        }
    }
}

/// A unit that makes one call with no bytes on its handle 0, then runs on.
fn caller() {
    let _ = send_on(0, 0, &[]);
    loop {
        unit::yield_now();
    }
}

/// A unit passed the console and no capability for itself: it can create nothing (FS-9).
fn bare() {
    unit::set_console(0);
    println!(
        "smoke: a unit not passed itself: create-endpoint {:?}, create-memory {:?}, start-thread {:?}; with the console: {:?}",
        unit::create_endpoint(999).err(),
        unit::create_memory(999, 1).err(),
        unit::start_thread(999, second, abi::STACK_TOP).err(),
        unit::create_endpoint(0).err()
    );
}

fn child() {
    // Handles: 0 the shared memory, 1 the endpoint, 2 the console, 3 the unit itself.
    unit::set_console(2);
    println!("smoke: child, passed itself, creates an endpoint: {:?}", unit::create_endpoint(3).is_ok());
    println!("smoke: child maps: {:?}", unit::map(0, SHARED, right::READ | right::WRITE));
    let text = *b"hello from the child";
    let handles = [0u64];
    let mut answer = [0u8; 16];
    let mut call = Call {
        send: Message { bytes: text.as_ptr() as u64, length: text.len() as u64, capabilities: handles.as_ptr() as u64, capability_count: 1 },
        reply: Buffer { bytes: answer.as_mut_ptr() as u64, most_bytes: 16, capabilities: 0, most_capabilities: 0 },
        reply_length: 0,
        reply_capability_count: 0,
        stamp: Stamp::empty(),
    };
    let result = unit::call(1, &mut call);
    println!(
        "smoke: child's call: {result:?}, reply {:?} from unit {}",
        core::str::from_utf8(&answer[..call.reply_length as usize]),
        call.stamp.unit
    );
    println!("smoke: child creates after its creator's revoke: {:?}", unit::create_endpoint(3).err());

    // A capability moved in a call (FS-12): it leaves with what was derived from it and with
    // its mapping, and a call that is refused moves nothing.
    const SECOND: u64 = 0x4100_0000;
    let moved = unit::derive(0, right::READ | right::MAP).unwrap();
    let below = unit::derive(moved, right::READ).unwrap();
    println!("smoke: child maps what it will move: {:?}", unit::map(moved, SECOND, right::READ));
    println!("smoke: moved and copied at once: {:?}", send(&[moved | abi::MOVE, moved]).err());
    println!("smoke: moved beside a handle not held: {:?}", send(&[moved | abi::MOVE, 999]).err());
    println!("smoke: after the refusals the child holds it: {:?}", holds(moved));
    println!("smoke: child moves it: {:?}", send(&[moved | abi::MOVE]));
    println!("smoke: after the move: {:?}; what was derived from it, revoked by the receiver: {:?}", holds(moved).err(), holds(below).err());
    let again = unit::derive(0, right::READ | right::MAP).unwrap();
    println!("smoke: its mapping went with it, so the address maps again: {:?}", unit::map(again, SECOND, right::READ));

    let mut count = 0u64;
    loop {
        count += 1;
        // SAFETY: the page at SHARED was mapped writable above.
        unsafe { write_volatile(SHARED as *mut u64, count) };
    }
}

/// Whether a handle names a capability: derives from it and drops the derivation.
fn holds(handle: u64) -> Result<(), abi::Refusal> {
    unit::derive(handle, 0).and_then(unit::drop_capability)
}

/// A call on the child's endpoint with no bytes and these capabilities.
fn send(handles: &[u64]) -> Result<(), abi::Refusal> {
    send_on(1, 0, handles)
}

/// A call on an endpoint with `length` bytes at address 0 and these capabilities.
fn send_on(endpoint: u64, length: u64, handles: &[u64]) -> Result<(), abi::Refusal> {
    let mut call = Call {
        send: Message { bytes: 0, length, capabilities: handles.as_ptr() as u64, capability_count: handles.len() as u64 },
        reply: Buffer { bytes: 0, most_bytes: 0, capabilities: 0, most_capabilities: 0 },
        reply_length: 0,
        reply_capability_count: 0,
        stamp: Stamp::empty(),
    };
    unit::call(endpoint, &mut call)
}

/// A unit from the first unit's own image, with these capabilities.
fn create(pass: &[Pass]) -> Result<u64, abi::Refusal> {
    create_with(pass, 1 << 20)
}

fn create_with(pass: &[Pass], quota: u64) -> Result<u64, abi::Refusal> {
    create_told(pass, quota, abi::NO_HANDLE)
}

/// As `create_with`, the unit's faults going to the endpoint `fault`.
fn create_told(pass: &[Pass], quota: u64, fault: u64) -> Result<u64, abi::Refusal> {
    create_as(first::IMAGE, pass, quota, 10, fault)
}

/// A unit from the image `image` names, with this quota, share and fault endpoint.
fn create_as(image: u64, pass: &[Pass], quota: u64, share: u64, fault: u64) -> Result<u64, abi::Refusal> {
    unit::create_unit(&CreateUnit {
        image,
        quota,
        share,
        lineage: 0,
        lineage_length: 0,
        name_lineage: abi::NO_HANDLE,
        labels: 0,
        label_count: 0,
        clearance: 0,
        clearance_count: 0,
        fault,
        pass: pass.as_ptr() as u64,
        pass_count: pass.len() as u64,
    })
}

/// One `receive` taking at most `most` bytes: its result, what the kernel wrote, the bytes.
fn receive_fault(endpoint: u64, most: u64) -> (Result<(), abi::Refusal>, Receive, Fault) {
    let mut fault = Fault { unit: 0, kind: 0, address: 0 };
    let mut receive = Receive {
        buffer: Buffer { bytes: &raw mut fault as u64, most_bytes: most, capabilities: 0, most_capabilities: 0 },
        length: 0,
        capability_count: 0,
        reply: 0,
        stamp: Stamp::empty(),
    };
    let result = unit::receive(endpoint, &mut receive);
    (result, receive, fault)
}

/// Waits until a unit reads as faulted, or as ended.
fn settled(handle: u64) -> Result<u64, abi::Refusal> {
    loop {
        match unit::read_unit(handle, &mut []) {
            Ok(facts) if facts.state == abi::state::RUNNING => unit::yield_now(),
            Ok(facts) => return Ok(facts.state),
            Err(refusal) => return Err(refusal),
        }
    }
}

/// The fault message (FS-45): each kind of fault, the unit kept as faulted until it is ended,
/// and the three ways a faulted unit is ended instead.
fn faults() {
    let mut ids = [0u64; 4];
    let held = |ids: &mut [u64; 4]| unit::read_unit(first::SELF, ids).unwrap().held;
    let before = held(&mut ids);
    let told = unit::create_endpoint(first::SELF).unwrap();
    let receives = unit::derive(told, right::RECEIVE).unwrap();
    println!(
        "smoke: a fault endpoint: not held {:?}, without call {:?}, not an endpoint {:?}",
        create_told(&[], 1 << 20, 999).err(),
        create_told(&[], 1 << 20, receives).err(),
        create_told(&[], 1 << 20, first::SELF).err()
    );
    let _ = unit::drop_capability(receives);
    let cases = [
        (5, "reads what it did not map", abi::fault::MEMORY, UNMAPPED),
        (6, "halts the processor", abi::fault::INSTRUCTION, smoke_privileged as *const () as u64),
        (7, "divides by zero", abi::fault::DIVIDE, smoke_divides as *const () as u64),
        (8, "executes the kernel", abi::fault::MEMORY, KERNEL),
        (10, "reads the kernel's map of physical memory", abi::fault::MEMORY, PHYSICAL),
        (11, "writes to the kernel's map of physical memory", abi::fault::MEMORY, PHYSICAL),
    ];
    for (way, what, kind, address) in cases {
        let unit = create_told(&MANY[..way], 1 << 20, told).unwrap();
        // Every other one has faulted before the receiver comes; the others find it waiting.
        let waited = way % 2 == 0 && settled(unit) == Ok(abi::state::FAULTED);
        let (result, receive, fault) = receive_fault(told, 24);
        let facts = unit::read_unit(unit, &mut ids).unwrap();
        let as_said = fault.unit == facts.id && fault.kind == kind && fault.address == address;
        let as_a_call = receive.length == 24 && receive.capability_count == 0 && receive.stamp.unit == facts.id;
        println!(
            "smoke: a unit that {what}: receive {result:?}, kind {} at {:#x}, as expected: {}; no reply handle: {}; faulted: {}, holding {} KiB (waited for: {waited})",
            fault.kind,
            fault.address,
            as_said && as_a_call,
            receive.reply == abi::NO_HANDLE,
            facts.state == abi::state::FAULTED,
            facts.held >> 10
        );
        println!("smoke: end of the faulted unit: {:?}, then read {:?}", unit::end(unit), unit::read_unit(unit, &mut ids).err());
        let _ = unit::drop_capability(unit);
    }

    // No endpoint named: the unit is ended.
    let alone = create(&MANY[..5]).unwrap();
    println!("smoke: a fault with no one to tell: {:?}", settled(alone).err());
    let _ = unit::drop_capability(alone);

    // A receiver taking fewer than 24 bytes: the unit is ended, and the receiver gets the
    // call behind it.
    let small = create_told(&MANY[..5], 1 << 20, told).unwrap();
    let state = settled(small);
    let calls = [Pass { handle: told, rights: right::CALL }; 9];
    let behind = create(&calls).unwrap();
    for _ in 0..8 {
        unit::yield_now();
    }
    let (result, receive, _) = receive_fault(told, 8);
    println!(
        "smoke: a fault ({state:?}) met by a receiver of 8 bytes: receive {result:?} of {} bytes with a reply handle: {}; the faulted unit: {:?}",
        receive.length,
        receive.reply != abi::NO_HANDLE,
        settled(small).err()
    );
    let _ = (unit::end(behind), unit::drop_capability(behind), unit::drop_capability(small));
    let _ = unit::drop_capability(receive.reply);

    // The endpoint destroyed while the message waits on it: the unit is ended.
    let short = unit::create_endpoint(first::SELF).unwrap();
    let lost = create_told(&MANY[..7], 1 << 20, short).unwrap();
    let state = settled(lost);
    println!(
        "smoke: a fault ({state:?}) whose endpoint is dropped: {:?}; the faulted unit: {:?}",
        unit::drop_capability(short),
        settled(lost).err()
    );
    let _ = unit::drop_capability(lost);

    // Units made and ended, faulted or not, told of or not, leave nothing behind.
    let mut received = 0;
    for round in 0..600usize {
        let unit = create_told(&MANY[..5 + round % 4], 1 << 20, told).unwrap();
        if round % 3 == 0 {
            received += u64::from(receive_fault(told, 24).0.is_ok());
        } else if round % 3 == 1 {
            let _ = settled(unit);
        }
        let _ = (unit::end(unit), unit::drop_capability(unit));
    }
    let _ = unit::drop_capability(told);
    println!("smoke: 600 units faulted and ended, {received} faults received; held as before: {}", held(&mut ids) == before);
}

/// The seam of a timer tick before a fetch fault (`abi::seam`): a unit that executes the
/// kernel still faults with the kind memory at the address it aimed at. In a kernel without
/// test seams the call is refused, and the unit faults the same without the tick.
fn seam() {
    let told = unit::create_endpoint(first::SELF).unwrap();
    let go = unit::create_endpoint(first::SELF).unwrap();
    let mut pass = [Pass { handle: first::CONSOLE, rights: right::WRITE }; 12];
    pass[0] = Pass { handle: go, rights: right::CALL };
    let unit = create_told(&pass, 1 << 20, told).unwrap();
    // The unit waits in its call until the seam is armed for it.
    let (_, waiting, _) = receive_fault(go, 0);
    let reads = unit::derive(unit, right::READ).unwrap();
    let (without_end, not_a_unit, unknown) = (
        unit::test_seam(reads, abi::seam::TICK_BEFORE_FETCH_FAULT).err(),
        unit::test_seam(told, abi::seam::TICK_BEFORE_FETCH_FAULT).err(),
        unit::test_seam(unit, 999).err(),
    );
    let armed = unit::test_seam(unit, abi::seam::TICK_BEFORE_FETCH_FAULT);
    let nothing = Message { bytes: 0, length: 0, capabilities: 0, capability_count: 0 };
    let _ = unit::reply(waiting.reply, &nothing);
    let (result, _, fault) = receive_fault(told, 24);
    println!(
        "smoke: test-seam, a tick before the fetch faults: {armed:?}; without end {without_end:?}, on an endpoint {not_a_unit:?}, an unknown seam {unknown:?}"
    );
    println!(
        "smoke: a unit that executes the kernel, after test-seam {armed:?}: receive {result:?}, kind {} at {:#x}, as expected: {}",
        fault.kind,
        fault.address,
        fault.kind == abi::fault::MEMORY && fault.address == KERNEL
    );
    let _ = (unit::end(unit), unit::drop_capability(reads), unit::drop_capability(unit));
    let _ = (unit::drop_capability(told), unit::drop_capability(go));
}

fn parent(capabilities: u64) {
    unit::set_console(first::CONSOLE);
    println!("smoke: unit 1 started with {capabilities} capabilities");
    if let Some(case) = option_env!("DROMOS_PANIC") {
        stops_the_kernel(case);
    }
    let memory = unit::create_memory(first::SELF, 1).unwrap();
    println!("smoke: map: {:?}", unit::map(memory, SHARED, right::READ | right::WRITE));
    println!("smoke: new memory reads {}", counter());
    let endpoint = unit::create_endpoint(first::SELF).unwrap();

    // Creating needs a capability for the unit itself, with the right (FS-9).
    let console = Pass { handle: first::CONSOLE, rights: right::WRITE };
    let bare = create(&[console]).unwrap();
    let reads = unit::derive(first::SELF, right::READ).unwrap();
    println!(
        "smoke: create-endpoint with no handle {:?}, without the right {:?}, with another unit {:?}, with the console {:?}",
        unit::create_endpoint(999).err(),
        unit::create_endpoint(reads).err(),
        unit::create_endpoint(bare).err(),
        unit::create_endpoint(first::CONSOLE).err()
    );
    println!(
        "smoke: create-memory without the right {:?}, start-thread without it {:?}; a unit passed itself to end: {:?}",
        unit::create_memory(reads, 1).err(),
        unit::start_thread(reads, second, abi::STACK_TOP).err(),
        create(&[Pass { handle: abi::ITSELF, rights: right::READ | right::END }]).err()
    );
    let mut ids = [0u64; 4];
    while unit::read_unit(bare, &mut ids).is_ok() {
        unit::yield_now();
    }

    let created = create(&[
        Pass { handle: memory, rights: right::READ | right::WRITE | right::MAP },
        Pass { handle: endpoint, rights: right::CALL },
        console,
        Pass { handle: abi::ITSELF, rights: right::READ | right::CREATE },
    ]);
    println!("smoke: create-unit: {created:?}");
    let Ok(child) = created else { return };

    let mut bytes = [0u8; 64];
    let mut handles = [0u64; 8];
    let mut receive = Receive {
        buffer: Buffer { bytes: bytes.as_mut_ptr() as u64, most_bytes: 64, capabilities: handles.as_mut_ptr() as u64, most_capabilities: 8 },
        length: 0,
        capability_count: 0,
        reply: 0,
        stamp: Stamp::empty(),
    };
    let result = unit::receive(endpoint, &mut receive);
    println!(
        "smoke: receive: {result:?}, {:?} from unit {}, {} capability, handle {:#x}",
        core::str::from_utf8(&bytes[..receive.length as usize]),
        receive.stamp.unit,
        receive.capability_count,
        handles[0]
    );
    println!("smoke: the capability received allows write: {:?}", unit::derive(handles[0], right::WRITE).is_ok());
    println!("smoke: revoke of the child's capability for itself: {:?}", unit::revoke(child));
    let answer = *b"welcome";
    let message = Message { bytes: answer.as_ptr() as u64, length: answer.len() as u64, capabilities: 0, capability_count: 0 };
    println!("smoke: reply: {:?}", unit::reply(receive.reply, &message));
    println!("smoke: second reply: {:?}", unit::reply(receive.reply, &message));

    let result = unit::receive(endpoint, &mut receive);
    println!(
        "smoke: receive of a moved capability: {result:?}, {} capability, read and map: {:?}, write: {:?}",
        receive.capability_count,
        unit::derive(handles[0], right::READ | right::MAP).is_ok(),
        unit::derive(handles[0], right::WRITE).err()
    );
    println!("smoke: revoke of what was moved here: {:?}", unit::revoke(handles[0]));
    let nothing = Message { bytes: 0, length: 0, capabilities: 0, capability_count: 0 };
    println!("smoke: reply: {:?}", unit::reply(receive.reply, &nothing));

    while counter() == 0 {
        unit::yield_now();
    }
    let facts = unit::read_unit(child, &mut ids).unwrap();
    println!(
        "smoke: child is unit {} of {}, quota {} KiB, holds {} KiB, share {}",
        facts.id, facts.creator, facts.quota >> 10, facts.held >> 10, facts.share
    );
    let own = unit::read_unit(first::SELF, &mut ids).unwrap();
    println!("smoke: unit 1 created {} unit(s): {}, share left {}", own.created, ids[0], own.share);

    println!("smoke: end: {:?}", unit::end(child));
    let stopped_at = counter();
    let used = |ids: &mut [u64; 4]| unit::read_unit(first::SELF, ids).unwrap().used_nanoseconds;
    let start = used(&mut ids);
    while used(&mut ids) < start + 200_000_000 {}
    println!("smoke: counter {} at the end, {} after 200 ms", stopped_at, counter());
    println!(
        "smoke: read ended unit: {:?}; drop of its capability: {:?}",
        unit::read_unit(child, &mut ids).err(),
        unit::drop_capability(child)
    );
    let own = unit::read_unit(first::SELF, &mut ids).unwrap();
    println!("smoke: unit 1 has {} unit(s), share {}, holds {} KiB", own.created, own.share, own.held >> 10);
    println!("smoke: bad handle: {:?}, bad call: {:?}", unit::drop_capability(999), unit::raw(77, 0, 0, 0, 0, 0, 0).0);

    // Area 1.2 in the unit's own table: the handle before the arguments (FS-8), the right
    // (FS-10), a subset only (FS-11), revoke and what it leaves (FS-13, FS-14), and nothing
    // held more for the calls refused.
    let held = |ids: &mut [u64; 4]| unit::read_unit(first::SELF, ids).unwrap().held;
    let before = held(&mut ids);
    println!(
        "smoke: no handle: map {:?}, declassify {:?}; declassify of memory: {:?}",
        unit::map(999, 0, 0).err(),
        abi::Refusal::from_status(unit::raw(abi::call::DECLASSIFY, 999, 0, 0, 0, 0, 0).0),
        abi::Refusal::from_status(unit::raw(abi::call::DECLASSIFY, memory, 0, 0, 0, 0, 0).0)
    );
    let read = unit::derive(memory, right::READ | right::MAP).unwrap();
    println!(
        "smoke: more than the source: derive {:?}, map to write {:?}",
        unit::derive(read, right::READ | right::WRITE).err(),
        unit::map(read, 0x4200_0000, right::READ | right::WRITE).err()
    );
    let deeper = unit::derive(unit::derive(read, right::READ).unwrap(), right::READ).unwrap();
    let beside = unit::derive(memory, right::READ).unwrap();
    println!(
        "smoke: revoke: {:?}; below it {:?}, itself {:?}, beside it {:?}",
        unit::revoke(read),
        holds(deeper).err(),
        holds(read),
        holds(beside)
    );
    let _ = (unit::drop_capability(read), unit::drop_capability(beside));
    println!("smoke: held as before: {}", held(&mut ids) == before);

    // What is wrong with a handle is said first (FS-64): each call here is wrong twice.
    let receives = unit::derive(endpoint, right::RECEIVE).unwrap();
    let mute = unit::derive(first::CONSOLE, 0).unwrap();
    let unmapped = unit::derive(memory, right::READ).unwrap();
    println!(
        "smoke: handle first: call too long without the right {:?}, too long with a handle not held {:?}, with a handle held {:?}",
        send_on(receives, 4097, &[]).err(),
        send_on(endpoint, 4097, &[999]).err(),
        send_on(endpoint, 4097, &[memory]).err()
    );
    println!(
        "smoke: handle first: write-console too long {:?}, map at 0 {:?}, create-unit with a bad quota {:?}",
        abi::Refusal::from_status(unit::raw(abi::call::WRITE_CONSOLE, mute, 0, 5000, 0, 0, 0).0),
        unit::map(unmapped, 0, right::READ).err(),
        create_with(&[Pass { handle: 999, rights: 0 }], 4097).err()
    );
    let _ = (unit::drop_capability(receives), unit::drop_capability(mute), unit::drop_capability(unmapped));

    // A receiver waiting through a capability that is revoked receives nothing (FS-13): the
    // call that would have reached it wakes it, and goes to the next receiver.
    const WAITER: u64 = 0x5100_0000;
    let served = unit::create_endpoint(first::SELF).unwrap();
    let through = unit::derive(served, right::RECEIVE).unwrap();
    THROUGH.store(through, Relaxed);
    SERVED.store(served, Relaxed);
    let stack = unit::create_memory(first::SELF, 2).unwrap();
    unit::map(stack, WAITER, right::READ | right::WRITE).unwrap();
    unit::start_thread(first::SELF, waiter, WAITER + 2 * abi::PAGE).unwrap();
    while WAITING.load(Relaxed) == 0 {
        unit::yield_now();
    }
    for _ in 0..8 {
        unit::yield_now();
    }
    println!("smoke: revoke while a thread waits: {:?}; it has returned: {}", unit::revoke(served), SAW.load(Relaxed) != u64::MAX);
    let result = send_on(served, 0, &[]);
    println!(
        "smoke: the call behind it: {result:?}; the waiting receive returned {:?}",
        abi::Refusal::from_status(SAW.load(Relaxed))
    );

    // A create-unit refused once the creator's handle is made leaves the creator's table as
    // it was, to the page: the table is filled to the end of a page first.
    let mut filled = [0u64; 32];
    let mut count = 0;
    loop {
        filled[count] = unit::derive(first::SELF, right::READ).unwrap();
        count += 1;
        if filled[count - 1] & 31 == 31 || count == 32 {
            break;
        }
    }
    let before = held(&mut ids);
    let refused = create_with(&MANY, facts.held).err();
    println!("smoke: create-unit with more passes than its quota: {refused:?}; held as before: {}", held(&mut ids) == before);
    for handle in &filled[..count] {
        let _ = unit::drop_capability(*handle);
    }

    faults();
    seam();
    calls();
    quotas();
    stamps();
    faults_and_kernel();
    security();

    println!("smoke: write to the kernel: {:?}", unit::raw(abi::call::STAMP, 0xFFFF_FFFF_8010_0000, 0, 0, 0, 0, 0).0);

    const STACK: u64 = 0x5000_0000;
    let stack = unit::create_memory(first::SELF, 2).unwrap();
    unit::map(stack, STACK, right::READ | right::WRITE).unwrap();
    println!("smoke: start-thread: {:?}", unit::start_thread(first::SELF, second, STACK + 2 * abi::PAGE));
    while marker() == 0 {
        unit::yield_now();
    }
    println!("smoke: the second thread wrote {:#x}", marker());
    println!("smoke: done; now reading the kernel's memory");
    // SAFETY: none: this is the fault the kernel must answer by ending the unit.
    let stolen = unsafe { read_volatile(0xFFFF_FFFF_8010_6000 as *const u64) };
    println!("smoke: READ THE KERNEL: {stolen:#x}");
}
