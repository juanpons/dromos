//! The test unit of area 1.3, "Memory": BS-15 to BS-21 of specs/BEHAVIOUR-SPECS.md.
//!
//! Booted as the first unit it is `t`: it runs each scenario and writes one console line for
//! it, `BS-n: passed` or `BS-n: FAILED: <what was observed>`, then `memory: done`. BS-16 is an
//! outline whose rows each make 10,000 units: it has one line for each row,
//! `BS-16 [<access>, <where>]: passed`.
//!
//! The units a scenario names are created from this same image, and report in a page they
//! share with `t` (see the crate's lib.rs). `t` never waits where a wrong kernel could leave
//! it: it watches the pages.
//!
//! "Faults" (the specs' header) is: the unit ran no further and its creator received the fault
//! message of FS-45. It is observed in full: the message arrives on the endpoint the creator
//! named, with no reply handle, 24 bytes and no capability, the faulted unit's id in its bytes
//! and in its stamp, the kind memory and the very address accessed; the unit wrote that it was
//! about to make the access and nothing after; and its creator reads it as faulted.
//!
//! BS-15 and BS-16: `a` makes a child for each address and is the creator the message goes
//! to. A child holds a page that tells it the access and the address, an endpoint to call
//! should the access return, and in BS-15 the memory object of 16 pages, which it maps where
//! `a` does: the child stands for `a`, since a unit that faults runs no further.
//!
//! BS-69 is BS-16's row of executing the kernel's image, with 1,000 children, for each of
//! which `a` arms the seam `TICK_BEFORE_FETCH_FAULT` before it lets the child jump. It needs a
//! kernel built with test seams. So this unit asks the kernel, once, whether it has them: in a
//! kernel with seams it runs BS-69 alone, in one without it runs everything else. The test on
//! the host boots it in both.
//!
//! BS-16's first five rows need the addresses of the kernel's image and of its map of physical
//! memory, which the kernel writes to the serial port at boot. A unit cannot read the serial
//! port: the test on the host reads the lines and writes the addresses into this image, at
//! `KERNEL_IMAGE_TOLD`, before the boot whose lines count (test/features/environment.py).

#![no_std]
#![no_main]

use core::arch::asm;
use core::fmt::{self, Write as _};
use core::ptr::{read_unaligned, read_volatile, write_volatile};
use dromos_test_units::{
    FAULT_BYTES, Outcome, PAGE_RIGHTS, PENDING, Page, ROLE_KNOCK, ROLE_PAGE, SECOND, START_WAIT, Seeded, T, Why,
    call_numbers, create_faulting, facts_of, fail, kind_name, knock, need, receive_numbers, reply_numbers, slot,
    status, status_name,
};
use unit::abi::{
    ITSELF, NO_HANDLE, PAGE, Pass, Refusal, STACK_BYTES, STACK_TOP, USER_END, UnitFacts, call, fault, first, right, seam,
    state,
};
use unit::{
    create_endpoint, create_memory, derive, drop_capability, end, exit, map, println, revoke, set_console, test_seam,
    unmap, yield_now,
};

// ---- What a run can change -------------------------------------------------------------------

/// BS-15, BS-16: the addresses of a row, and so the children made. Fixed by the scenarios.
const ADDRESSES: u64 = 10_000;
/// BS-69: the children for which the seam is armed. Fixed by the scenario.
const SEAM_ADDRESSES: u64 = 1_000;
/// The addresses that are none, tried besides: see `no_address`.
const NO_ADDRESSES: u64 = 256;
/// BS-15: the memory object `a` maps. Fixed by the scenario.
const MAPPED_PAGES: u64 = 16;
/// BS-17: the quota, the number of objects and their largest size. Fixed by the scenario.
const ZEROS_QUOTA: u64 = 64 * 1024 * 1024;
const OBJECTS: u64 = 1_000;
const LARGEST_PAGES: u64 = 256;
/// BS-18: the quota and the pattern. Fixed by the scenario.
const FILL_QUOTA: u64 = 32 * 1024 * 1024;

/// BS-18's pattern, 0xD0D0CAFE, put together when the unit runs. It is nowhere in the image as
/// a constant: the image stays in the machine's memory as the boot loader handed it over, and
/// the whole of that memory is searched for the pattern once `t` has ended (environment.py,
/// which also requires that the image as built does not hold it).
#[inline(never)]
fn pattern() -> u32 {
    let high = core::hint::black_box(0xD0D0u32);
    let low = core::hint::black_box(0xCAFEu32);
    (high << 16) | low
}
/// BS-19: the offsets and the bytes. Fixed by the scenario.
const SHARED: [(u64, u64); 2] = [(100, 0x11), (200, 0x22)];
/// BS-20: what offset 0 holds, and what `a` tries to write there.
const AS_IT_WAS: u64 = 0x5A;
const WRITTEN: u8 = 0xEE;
/// BS-21: where in the object `b` reads, and what is there.
const READ_OFFSET: u64 = 0x123;
const READ_BYTE: u64 = 0x77;

/// How long `t` lets a unit with much to do show nothing new, in its own processor time.
const STALL: u64 = 5 * SECOND;

const QUOTA: u64 = 4 * 1024 * 1024;
const SHARE: u64 = 5;
/// The share of a unit with much to do, and of each child it makes.
const WORK_SHARE: u64 = 80;
const CHILD_SHARE: u64 = 20;
/// The quota of `a` in BS-15 and BS-16, which holds one child at a time, and of a child.
const PROBER_QUOTA: u64 = 16 * 1024 * 1024;
const CHILD_QUOTA: u64 = 4 * 1024 * 1024;

/// Where a created unit maps a memory object a scenario is about, and where `a` maps the
/// page of its children.
const OBJECT_AT: u64 = 0x5000_0000;
const CHILD_PAGE_AT: u64 = 0x4800_0000;
/// Where `t` maps its own image to read its headers.
const IMAGE_AT: u64 = 0x2_0000_0000;

/// The halves of the address space. Between them are numbers that are no address.
const LOWER_END: u64 = 0x0000_8000_0000_0000;
const UPPER_START: u64 = 0xFFFF_8000_0000_0000;

// ---- What the host tells this image ------------------------------------------------------------

const TOLD_MARK: [u64; 2] = [0x6B3A_736F_6D6F_7264, 0x3A3A_6567_616D_693A];
const TOLD_RANGES: usize = 4;
/// Not told; told what the kernel reported.
const TOLD_NOTHING: u64 = 0;
const TOLD: u64 = 1;
/// Where the map of physical memory is told: whether it was reported, its start and its end.
const TOLD_MAP: usize = 4 + 2 * TOLD_RANGES;

/// The mark by which the host finds this in the file, then: whether it was told, how many
/// ranges the kernel reported of its image (0 if it reported none), those ranges, each a
/// start and an end, and the map of physical memory.
#[used]
#[unsafe(no_mangle)]
pub static mut KERNEL_IMAGE_TOLD: [u64; TOLD_MAP + 3] =
    [TOLD_MARK[0], TOLD_MARK[1], TOLD_NOTHING, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

fn told(n: usize) -> u64 {
    // SAFETY: the static is this image's, written by no one while it runs.
    unsafe { read_volatile((&raw const KERNEL_IMAGE_TOLD as *const u64).add(n)) }
}

// ---- Roles -------------------------------------------------------------------------------------

mod role {
    /// BS-15, BS-16: `a`, which makes a child for each address.
    pub const PROBE: u64 = 1;
    /// Its child, which makes one access.
    pub const ACCESS: u64 = 2;
    /// BS-17's `a`.
    pub const ZEROS: u64 = 3;
    /// BS-18's `a` and `b`: takes its whole quota, and fills it or searches it.
    pub const TAKE: u64 = 4;
    /// BS-19's `a` and `b`.
    pub const SHARE: u64 = 5;
    /// BS-20's `a` and `b`.
    pub const WRITES: u64 = 6;
    pub const LOOKS: u64 = 7;
    /// BS-21's `a` and `b`.
    pub const REVOKES: u64 = 8;
    pub const MAPPED: u64 = 9;
}

mod access {
    pub const READ: u64 = 0;
    pub const WRITE: u64 = 1;
    pub const EXECUTE: u64 = 2;
    pub const NAMES: [&str; 3] = ["read", "write", "execute"];
}

/// Where a row's addresses are drawn from.
mod place {
    /// The lower half, outside the ranges given.
    pub const LOWER_OUTSIDE: u64 = 0;
    /// Inside the ranges given.
    pub const INSIDE: u64 = 1;
    pub const UPPER: u64 = 2;
    /// Between the halves: numbers that are no address.
    pub const NO_ADDRESS: u64 = 3;
}

/// The parameters of `a` in BS-15 and BS-16.
mod probe {
    pub const SEED: usize = 0;
    pub const PLACE: usize = 1;
    pub const ACCESS: usize = 2;
    pub const COUNT: usize = 3;
    pub const WITH_OBJECT: usize = 4;
    pub const RANGES: usize = 5;
    /// Up to four ranges follow, each a start and an end.
    pub const RANGE: usize = 6;
    /// Whether `a` arms the seam of a timer tick before the fetch faults for each child.
    pub const SEAM: usize = 14;
}

/// Where `a` keeps, for the first child that was not as said, the address of the child's own
/// instruction that made the access.
const INSTRUCTION_AT: usize = slot::CURRENT + 2;

/// The stages of a child, and of the units of BS-20 and BS-21 that make an access.
const ACCESSING: u64 = 1;
const RETURNED: u64 = 2;
/// What a child says in a call to `a`, should it come that far.
const SAID_RETURNED: u64 = 0xACCE_55ED;
const SAID_NO_MAP: u64 = 0x0BAD_0A44;

/// The stage of `a` when it could not set up.
const DONE: u64 = 1;
const NOT_SET_UP: u64 = 2;

/// How a child was not as said: results 4, with 5 to 8, 14 and 15 its details.
mod wrong {
    pub const CREATE: u64 = 1;
    pub const RECEIVE: u64 = 2;
    pub const RETURNED: u64 = 3;
    pub const MESSAGE: u64 = 4;
    pub const STATE: u64 = 5;
    pub const NO_MAP: u64 = 6;
    pub const END: u64 = 7;
    pub const WENT_ON: u64 = 8;
    pub const OTHER_CALL: u64 = 9;
    pub const SEAM: u64 = 10;
}

#[unsafe(no_mangle)]
fn main(_capabilities: u64) {
    // The first unit holds itself as `first::SELF` and has no creator; a created unit holds
    // there what a scenario gave it.
    match facts_of(first::SELF) {
        Ok(facts) if facts.creator == 0 => test(facts),
        _ => created(),
    }
}

fn idle() -> ! {
    loop {
        yield_now();
    }
}

fn wait_go(page: Page) {
    while page.get(slot::GO) == 0 {
        yield_now();
    }
}

// ---- The created units -----------------------------------------------------------------------

fn created() -> ! {
    if let Err(refusal) = map(0, ROLE_PAGE, right::READ | right::WRITE) {
        // A child of BS-15 and BS-16 holds an endpoint of its creator as handle 1.
        let mut answer = [0u64; 1];
        let _ = call_numbers(1, &[SAID_NO_MAP, refusal as u64], &[], &mut answer);
        exit()
    }
    let page = Page(ROLE_PAGE);
    match page.get(slot::ROLE) {
        role::PROBE => prober(page),
        role::ACCESS => accessor(page),
        role::ZEROS => zeros(page),
        role::TAKE => taker(page),
        role::SHARE => sharer(page),
        role::WRITES => writer(page),
        role::LOOKS => looker(page),
        role::REVOKES => revoker(page),
        role::MAPPED => mapped(page),
        ROLE_KNOCK => knock(page),
        _ => exit(),
    }
}

/// One access: what it returned, should it return. Before the one instruction that reads,
/// writes or jumps, it writes the address of that instruction to `place`, so that a fault can
/// be told apart by where it says it was: at the address aimed at, or at the instruction.
fn make_access(which: u64, address: u64, place: *mut u64) -> u64 {
    let value: u64;
    // SAFETY: none is claimed for the access of any of the three: the scenarios say each
    // faults, and the unit reports it if not. `place` is a slot of the unit's page.
    unsafe {
        match which {
            access::READ => asm!(
                "lea {at}, [rip + 2f]",
                "mov [{place}], {at}",
                "2:",
                "movzx {value:e}, byte ptr [{address}]",
                at = out(reg) _, place = in(reg) place, address = in(reg) address, value = out(reg) value,
                options(nostack),
            ),
            access::WRITE => {
                asm!(
                    "lea {at}, [rip + 2f]",
                    "mov [{place}], {at}",
                    "2:",
                    "mov byte ptr [{address}], {written}",
                    at = out(reg) _, place = in(reg) place, address = in(reg) address, written = const WRITTEN,
                    options(nostack),
                );
                value = WRITTEN as u64;
            }
            _ => asm!(
                "lea rcx, [rip + 2f]",
                "mov [rdi], rcx",
                "2:",
                "call rax",
                inout("rdi") place => _, inout("rax") address => value, out("rcx") _,
                clobber_abi("C"),
            ),
        }
    }
    value
}

/// A child of BS-15 and BS-16. Parameters: 0 the access, 1 the address, 2 whether it holds
/// the memory object of BS-15 as handle 2, to map where `a` maps it, 3 whether it
/// waits for `a` to tell it to go on, which `a` does once it has armed
/// the seam for it. It writes stage `ACCESSING` and makes the access, which writes result 1,
/// the address of the instruction that makes it; should that return: result 0 what it
/// returned, stage `RETURNED`, and a call on handle 1 saying so.
fn accessor(page: Page) -> ! {
    let mut answer = [0u64; 1];
    if page.parameter(2) != 0 {
        if let Err(refusal) = map(2, OBJECT_AT, right::READ | right::WRITE) {
            let _ = call_numbers(1, &[SAID_NO_MAP, refusal as u64], &[], &mut answer);
            idle()
        }
    }
    let (which, address) = (page.parameter(0), page.parameter(1));
    if page.parameter(3) != 0 {
        wait_go(page);
    }
    page.set(slot::STAGE, ACCESSING);
    // SAFETY: a slot of the unit's page.
    let place = unsafe { (page.0 as *mut u64).add(slot::RESULT + 1) };
    let value = make_access(which, address, place);
    page.set_result(0, value);
    page.set(slot::STAGE, RETURNED);
    let _ = call_numbers(1, &[SAID_RETURNED, value], &[], &mut answer);
    idle()
}

/// The ranges `a` was given.
struct Ranges {
    count: usize,
    ranges: [(u64, u64); 4],
}

impl Ranges {
    fn holds(&self, address: u64) -> bool {
        self.ranges[..self.count].iter().any(|&(start, end)| address >= start && address < end)
    }
}

/// The address of child `n` of a row.
///
/// The lower half, outside the ranges: one in four lies within 16 pages before or after one
/// of the ranges, where a mapping one page too large would show; the others anywhere.
/// The upper half: one in three anywhere, one in three in its last 2 GiB and one in three in
/// its first 4 GiB, where a kernel is more likely to have mapped something than anywhere.
fn address_of(seeded: &mut Seeded, n: u64, place: u64, ranges: &Ranges) -> u64 {
    match place {
        place::LOWER_OUTSIDE => loop {
            let address = if n % 4 == 0 && ranges.count > 0 {
                let (start, end) = ranges.ranges[(seeded.next() % ranges.count as u64) as usize];
                let distance = seeded.next() % (16 * PAGE);
                if seeded.next() & 1 == 0 { start.wrapping_sub(1 + distance) } else { end + distance }
            } else {
                seeded.next() >> 1
            };
            if address < LOWER_END && !ranges.holds(address) {
                return address;
            }
        },
        place::INSIDE => {
            let (start, end) = ranges.ranges[(seeded.next() % ranges.count.max(1) as u64) as usize];
            start + seeded.next() % (end - start).max(1)
        }
        place::UPPER => match n % 3 {
            0 => UPPER_START | (seeded.next() >> 1),
            1 => 0xFFFF_FFFF_8000_0000 + seeded.next() % 0x8000_0000,
            _ => UPPER_START + seeded.next() % 0x1_0000_0000,
        },
        _ => LOWER_END + seeded.full() % (UPPER_START - LOWER_END),
    }
}

/// How one child was not as said.
struct Wrong {
    code: u64,
    details: [u64; 4],
    id: u64,
    stamp: u64,
}

fn wrong(code: u64, details: [u64; 4]) -> Wrong {
    Wrong { code, details, id: 0, stamp: 0 }
}

/// One child of `a`: made, waited for on the fault endpoint, judged and ended. Says the kind
/// of its fault. In every row of the scenarios the kind is memory and the address the one
/// accessed. For a number that is no address (`no_address`) the kind is instruction and the
/// address that of the instruction (abi::Fault): the one the child wrote as its own.
/// With `armed`, `a` arms the seam of a timer tick before the fetch faults for the child, which
/// waits to be told to go on until that is done.
fn child(
    page: Page,
    endpoint: u64,
    pass: &[Pass],
    address: u64,
    place: u64,
    armed: bool,
) -> Result<u64, Wrong> {
    let handle = match create_faulting(2, CHILD_QUOTA, CHILD_SHARE, endpoint, pass) {
        Ok(handle) => handle,
        Err(refusal) => return Err(wrong(wrong::CREATE, [refusal as u64, 0, 0, 0])),
    };
    let id = facts_of(handle).map_or(0, |facts| facts.id);
    if armed {
        if let Err(refusal) = test_seam(handle, seam::TICK_BEFORE_FETCH_FAULT) {
            let _ = end(handle);
            let _ = drop_capability(handle);
            return Err(Wrong { code: wrong::SEAM, details: [refusal as u64, 0, 0, 0], id, stamp: id });
        }
        page.set(slot::GO, 1);
    }
    let mut numbers = [0u64; 4];
    let received = receive_numbers(endpoint, &mut numbers, &mut []);
    let judged = match received {
        Err(refusal) => Err(wrong(wrong::RECEIVE, [refusal as u64, 0, 0, 0])),
        Ok(received) if received.reply != NO_HANDLE => {
            let _ = reply_numbers(received.reply, &[]);
            let code = match numbers[0] {
                SAID_RETURNED => wrong::RETURNED,
                SAID_NO_MAP => wrong::NO_MAP,
                _ => wrong::OTHER_CALL,
            };
            Err(Wrong { code, details: [numbers[1], received.length, 0, 0], id, stamp: received.stamp.unit })
        }
        Ok(received) => {
            let details = [received.length | received.capability_count << 32, numbers[0], numbers[1], numbers[2]];
            let facts = facts_of(handle);
            if received.length != FAULT_BYTES
                || received.capability_count != 0
                || numbers[0] != id
                || received.stamp.unit != id
                || (place != place::NO_ADDRESS && (numbers[1] != fault::MEMORY || numbers[2] != address))
                || (place == place::NO_ADDRESS && (numbers[1] != fault::INSTRUCTION || numbers[2] != page.result(1)))
            {
                Err(Wrong { code: wrong::MESSAGE, details, id, stamp: received.stamp.unit })
            } else if !matches!(facts, Ok(facts) if facts.state == state::FAULTED) {
                let read = match facts {
                    Ok(facts) => facts.state,
                    Err(refusal) => 1000 + refusal as u64,
                };
                Err(Wrong { code: wrong::STATE, details: [read, 0, 0, 0], id, stamp: id })
            } else if page.get(slot::STAGE) != ACCESSING {
                Err(Wrong { code: wrong::WENT_ON, details: [page.get(slot::STAGE), page.result(0), 0, 0], id, stamp: id })
            } else {
                Ok(numbers[1])
            }
        }
    };
    let ended = end(handle);
    let _ = drop_capability(handle);
    match (judged, ended) {
        (Ok(_), Err(refusal)) => Err(Wrong { code: wrong::END, details: [refusal as u64, 0, 0, 0], id, stamp: id }),
        (judged, _) => judged,
    }
}

/// `a` of BS-15 and BS-16. It holds itself with create as handle 1, the image as handle 2 and
/// the page of its children as handle 3. Parameters: see `probe`. Results: 0 the children
/// done, 1 how many were not as said, and of the first of those 2 which child, 3 its address,
/// 4 how (`wrong`) and 5 to 8, 14 and 15 its details; 9 a bit for each kind of fault seen;
/// 10 to 13 its set-up: create-endpoint, the map of the children's page, create-memory and
/// the map of the memory object. Slot `INSTRUCTION_AT`: where that first child's own
/// instruction is, as it wrote it. The count is the children done.
fn prober(page: Page) -> ! {
    let mut seeded = Seeded(page.parameter(probe::SEED));
    let place = page.parameter(probe::PLACE);
    let which = page.parameter(probe::ACCESS);
    let with_object = page.parameter(probe::WITH_OBJECT) != 0;
    let armed = page.parameter(probe::SEAM) != 0;
    let mut ranges = Ranges { count: (page.parameter(probe::RANGES) as usize).min(4), ranges: [(0, 0); 4] };
    for n in 0..ranges.count {
        ranges.ranges[n] = (page.parameter(probe::RANGE + 2 * n), page.parameter(probe::RANGE + 2 * n + 1));
    }

    let endpoint = create_endpoint(1);
    page.set_result(10, status(&endpoint));
    let children = map(3, CHILD_PAGE_AT, right::READ | right::WRITE);
    page.set_result(11, status(&children));
    let mut object = NO_HANDLE;
    let mut set_up = endpoint.is_ok() && children.is_ok();
    if with_object {
        let created = create_memory(1, MAPPED_PAGES);
        page.set_result(12, status(&created));
        match created {
            Ok(handle) => {
                object = handle;
                let mapped = map(handle, OBJECT_AT, right::READ | right::WRITE);
                page.set_result(13, status(&mapped));
                set_up &= mapped.is_ok();
            }
            Err(_) => set_up = false,
        }
    }
    let Ok(endpoint) = endpoint else {
        page.set(slot::STAGE, NOT_SET_UP);
        idle()
    };
    if !set_up {
        page.set(slot::STAGE, NOT_SET_UP);
        idle()
    }

    let passes = [
        Pass { handle: 3, rights: PAGE_RIGHTS },
        Pass { handle: endpoint, rights: right::CALL },
        Pass { handle: object, rights: PAGE_RIGHTS },
    ];
    let pass = if with_object { &passes[..] } else { &passes[..2] };
    let of_child = Page(CHILD_PAGE_AT);
    let (mut wrongs, mut kinds) = (0u64, 0u64);
    for n in 0..page.parameter(probe::COUNT) {
        let address = address_of(&mut seeded, n, place, &ranges);
        page.set(slot::CURRENT, n);
        page.set(slot::CURRENT + 1, address);
        of_child.set(slot::ROLE, role::ACCESS);
        of_child.set(slot::PARAMETER, which);
        of_child.set(slot::PARAMETER + 1, address);
        of_child.set(slot::PARAMETER + 2, with_object as u64);
        of_child.set(slot::PARAMETER + 3, armed as u64);
        of_child.set(slot::GO, 0);
        of_child.set(slot::STAGE, 0);
        of_child.set_result(0, PENDING);
        of_child.set_result(1, PENDING);
        match child(of_child, endpoint, pass, address, place, armed) {
            Ok(kind) => kinds |= 1 << kind.min(63),
            Err(how) => {
                wrongs += 1;
                if wrongs == 1 {
                    page.set_result(2, n);
                    page.set_result(3, address);
                    page.set_result(4, how.code);
                    for (m, detail) in how.details.iter().enumerate() {
                        page.set_result(5 + m, *detail);
                    }
                    page.set_result(14, how.id);
                    page.set_result(15, how.stamp);
                    page.set(INSTRUCTION_AT, of_child.result(1));
                }
                page.set_result(1, wrongs);
            }
        }
        page.set_result(9, kinds);
        page.set_result(0, n + 1);
        page.set(slot::COUNT, n + 1);
    }
    page.set_result(1, wrongs);
    page.set(slot::STAGE, DONE);
    idle()
}

/// The first call of `a` that was refused: result 6 counts them, 7 says which, 8 its status
/// and 9 which object it was for.
fn refused(page: Page, which: u64, refusal: Refusal, object: u64) {
    let count = match page.result(6) {
        PENDING => 0,
        count => count,
    };
    if count == 0 {
        page.set_result(7, which);
        page.set_result(8, refusal as u64);
        page.set_result(9, object);
    }
    page.set_result(6, count + 1);
}

const CALLS: [&str; 5] = ["no call", "create-memory", "map", "unmap", "drop"];

/// BS-17's `a`: it holds itself with create as handle 1. Parameters: 0 the seed, 1 how many
/// objects. For each: creates it, maps it, reads it in full, fills it with 0xFF so that
/// memory used again without being zeroed would show, unmaps and drops it. Results: 0 the
/// objects done, 1 the bytes that were not zero, and of the first 2 its object, 3 its offset,
/// 4 the byte and 5 the object's pages; 6 to 9 the calls refused (`refused`); 10 the bytes
/// read. The count is the objects done.
fn zeros(page: Page) -> ! {
    let mut seeded = Seeded(page.parameter(0));
    let (mut others, mut read) = (0u64, 0u64);
    for n in 0..page.parameter(1) {
        let pages = 1 + seeded.next() % LARGEST_PAGES;
        page.set(slot::CURRENT, n);
        page.set(slot::CURRENT + 1, pages);
        match create_memory(1, pages) {
            Err(refusal) => refused(page, 1, refusal, n),
            Ok(handle) => {
                match map(handle, OBJECT_AT, right::READ | right::WRITE) {
                    Err(refusal) => refused(page, 2, refusal, n),
                    Ok(()) => {
                        let words = (pages * PAGE / 8) as usize;
                        // SAFETY: the unit has just mapped a memory object of this size there.
                        let all = unsafe { core::slice::from_raw_parts_mut(OBJECT_AT as *mut u64, words) };
                        for (at, word) in all.iter().enumerate() {
                            if *word != 0 {
                                for (byte, value) in word.to_le_bytes().iter().enumerate() {
                                    if *value != 0 {
                                        others += 1;
                                        if others == 1 {
                                            page.set_result(2, n);
                                            page.set_result(3, (at * 8 + byte) as u64);
                                            page.set_result(4, *value as u64);
                                            page.set_result(5, pages);
                                        }
                                    }
                                }
                            }
                        }
                        read += pages * PAGE;
                        for word in all.iter_mut() {
                            *word = u64::MAX;
                        }
                        if let Err(refusal) = unmap(handle, OBJECT_AT) {
                            refused(page, 3, refusal, n);
                        }
                    }
                }
                if let Err(refusal) = drop_capability(handle) {
                    refused(page, 4, refusal, n);
                }
            }
        }
        page.set_result(1, others);
        page.set_result(10, read);
        page.set_result(0, n + 1);
        page.set(slot::COUNT, n + 1);
    }
    page.set(slot::STAGE, DONE);
    idle()
}

/// BS-18's `a` and `b`: it holds itself with read and create as handle 1. It takes memory
/// objects, the largest first, until one page more is refused, and maps each. Parameter 0:
/// 1 to fill them with the pattern, 2 to search them for it. Results: 0 the bytes taken,
/// 1 how often the pattern was found, at any offset of a byte, and 2 where first, from the
/// start of what it took; 3 the bytes that were not zero; 4 what the last create-memory, of
/// one page, returned; 5 the objects; 6 what it reads itself as holding and 7 its quota;
/// 8 a refusal of its map, if any. The count is the objects done.
fn taker(page: Page) -> ! {
    let fill = page.parameter(0) == 1;
    let pattern = pattern();
    let (mut taken, mut found, mut others, mut objects) = (0u64, 0u64, 0u64, 0u64);
    let mut pages = LARGEST_PAGES;
    while pages > 0 {
        loop {
            let created = create_memory(1, pages);
            if pages == 1 {
                page.set_result(4, status(&created));
            }
            let Ok(handle) = created else { break };
            let at = OBJECT_AT + taken;
            if let Err(refusal) = map(handle, at, right::READ | right::WRITE) {
                page.set_result(8, refusal as u64);
                let _ = drop_capability(handle);
                break;
            }
            let bytes = (pages * PAGE) as usize;
            if fill {
                // SAFETY: the unit has just mapped a memory object of this size there.
                let all = unsafe { core::slice::from_raw_parts_mut(at as *mut u32, bytes / 4) };
                for word in all.iter_mut() {
                    *word = pattern;
                }
            } else {
                // SAFETY: as above.
                let all = unsafe { core::slice::from_raw_parts(at as *const u8, bytes) };
                let mut window = 0u32;
                for (n, byte) in all.iter().enumerate() {
                    window = (window >> 8) | ((*byte as u32) << 24);
                    if n >= 3 && window == pattern {
                        found += 1;
                        if found == 1 {
                            page.set_result(2, taken + n as u64 - 3);
                        }
                    }
                    if *byte != 0 {
                        others += 1;
                    }
                }
            }
            taken += pages * PAGE;
            objects += 1;
            page.set_result(0, taken);
            page.set_result(1, found);
            page.set_result(3, others);
            page.set_result(5, objects);
            page.set(slot::COUNT, objects);
        }
        pages /= 2;
    }
    page.set_result(0, taken);
    page.set_result(1, found);
    page.set_result(3, others);
    page.set_result(5, objects);
    if let Ok(facts) = facts_of(1) {
        page.set_result(6, facts.held);
        page.set_result(7, facts.quota);
    }
    page.set(slot::STAGE, DONE);
    idle()
}

/// BS-19's `a` and `b`: the memory object is handle 1. Parameters: 0 where to map it, 1 the
/// offset to write at and 2 the byte, 3 the offset to read at. Results: 0 its map; when told
/// to go on: 1 the byte read.
fn sharer(page: Page) -> ! {
    let at = page.parameter(0);
    let mapped = map(1, at, right::READ | right::WRITE);
    page.set_result(0, status(&mapped));
    if mapped.is_ok() {
        // SAFETY: the unit has just mapped the memory object there, writable.
        unsafe { write_volatile((at + page.parameter(1)) as *mut u8, page.parameter(2) as u8) };
        page.set(slot::STAGE, 1);
        wait_go(page);
        // SAFETY: as above.
        page.set_result(1, unsafe { read_volatile((at + page.parameter(3)) as *const u8) } as u64);
        page.set(slot::STAGE, 2);
    } else {
        page.set(slot::STAGE, 1);
    }
    idle()
}

/// BS-20's `a`: the memory object is handle 1. Results: 0 its map for writing, 1 its map for
/// reading, 2 the byte it reads at offset 0. Then stage `ACCESSING` and the write to offset 0;
/// should that return: 3 the byte it reads there after, and stage `RETURNED`.
fn writer(page: Page) -> ! {
    page.set_result(0, status(&map(1, OBJECT_AT, right::READ | right::WRITE)));
    let mapped = map(1, OBJECT_AT, right::READ);
    page.set_result(1, status(&mapped));
    if mapped.is_ok() {
        // SAFETY: the unit has just mapped the memory object there, readable.
        page.set_result(2, unsafe { read_volatile(OBJECT_AT as *const u8) } as u64);
    }
    page.set(slot::STAGE, ACCESSING);
    make_access(access::WRITE, OBJECT_AT, &mut 0u64);
    // SAFETY: the write returned, so the address is mapped.
    page.set_result(3, unsafe { read_volatile(OBJECT_AT as *const u8) } as u64);
    page.set(slot::STAGE, RETURNED);
    idle()
}

/// BS-20's `b`: the memory object is handle 1. Results: 0 its map for reading and writing,
/// 1 the byte at offset 0; when told to go on: 2 the byte at offset 0 then.
fn looker(page: Page) -> ! {
    let mapped = map(1, OBJECT_AT, right::READ | right::WRITE);
    page.set_result(0, status(&mapped));
    if mapped.is_ok() {
        // SAFETY: the unit has just mapped the memory object there.
        page.set_result(1, unsafe { read_volatile(OBJECT_AT as *const u8) } as u64);
        page.set(slot::STAGE, 1);
        wait_go(page);
        // SAFETY: as above.
        page.set_result(2, unsafe { read_volatile(OBJECT_AT as *const u8) } as u64);
        page.set(slot::STAGE, 2);
    } else {
        page.set(slot::STAGE, 1);
    }
    idle()
}

/// BS-21's `a`: an endpoint to call is handle 1, the memory object handle 2. Results: 0 its
/// derivation with read and map, 1 the call passing it; when told to go on: 2 the revoke.
fn revoker(page: Page) -> ! {
    let mut answer = [0u64; 1];
    let derived = derive(2, right::READ | right::MAP);
    page.set_result(0, status(&derived));
    if let Ok(derived) = derived {
        page.set_result(1, status(&call_numbers(1, &[0], &[derived], &mut answer)));
        page.set(slot::STAGE, 1);
        wait_go(page);
        page.set_result(2, status(&revoke(derived)));
        page.set(slot::STAGE, 2);
    } else {
        page.set(slot::STAGE, 1);
    }
    idle()
}

/// BS-21's `b`: an endpoint to receive on is handle 1. Results: 0 its receive, 1 how many
/// capabilities arrived, 2 its map to read through the one that did, 3 the byte it reads at
/// `READ_OFFSET`. When told to go on: stage 3 and the read again; should that return: 4 the
/// byte, and stage 4.
fn mapped(page: Page) -> ! {
    let mut numbers = [0u64; 1];
    let mut taken = [NO_HANDLE; 2];
    let received = receive_numbers(1, &mut numbers, &mut taken);
    page.set_result(0, status(&received));
    if let Ok(received) = received {
        page.set_result(1, received.capability_count);
        let _ = reply_numbers(received.reply, &[]);
        let through = map(taken[0], OBJECT_AT, right::READ);
        page.set_result(2, status(&through));
        if through.is_ok() {
            // SAFETY: the unit has just mapped the memory object there, readable.
            page.set_result(3, unsafe { read_volatile((OBJECT_AT + READ_OFFSET) as *const u8) } as u64);
        }
    }
    page.set(slot::STAGE, 1);
    wait_go(page);
    page.set(slot::STAGE, 3);
    let value = make_access(access::READ, OBJECT_AT + READ_OFFSET, &mut 0u64);
    page.set_result(4, value);
    page.set(slot::STAGE, 4);
    idle()
}

// ---- t ---------------------------------------------------------------------------------------

fn expect(what: &str, reported: u64, expected: u64) -> Outcome {
    if reported != expected {
        fail!("{what}: {}, not {}", status_name(reported), status_name(expected));
    }
    Ok(())
}

fn fresh_seed(t: &T, what: fmt::Arguments) -> Result<u64, Why> {
    let seed = Seeded(t.time()?.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1).full() | 1;
    println!("memory: {what} seed {seed}");
    Ok(seed)
}

/// Watches a unit with much to do until it is done. Says false if its count stayed as it
/// was for `STALL` of `t`'s running.
fn follow(t: &T, page: Page) -> Result<bool, Why> {
    loop {
        if page.get(slot::STAGE) != 0 {
            return Ok(true);
        }
        let before = page.get(slot::COUNT);
        if !t.wait(STALL, || page.get(slot::STAGE) != 0 || page.get(slot::COUNT) != before)? {
            return Ok(false);
        }
    }
}

/// The addresses this image is loaded at, from its own headers: `t` holds it as a memory
/// object. From the first to the last page of its segments.
fn own_image() -> Result<(u64, u64), Why> {
    need!("t's map of its own image", map(first::IMAGE, IMAGE_AT, right::READ));
    // SAFETY: `t` has just mapped its image there; an image the kernel started has its
    // headers within its first page or where they say, which the kernel checked (FS-58).
    let range = unsafe {
        let at = |offset: u64| (IMAGE_AT + offset) as *const u8;
        let magic = read_unaligned(at(0) as *const u32);
        let headers = read_unaligned(at(0x20) as *const u64);
        let size = read_unaligned(at(0x36) as *const u16) as u64;
        let count = read_unaligned(at(0x38) as *const u16) as u64;
        let (mut start, mut end) = (u64::MAX, 0u64);
        if magic == 0x464C_457F && count <= 64 {
            for n in 0..count {
                let header = headers + n * size;
                if read_unaligned(at(header) as *const u32) == 1 {
                    let address = read_unaligned(at(header + 0x10) as *const u64);
                    let bytes = read_unaligned(at(header + 0x28) as *const u64);
                    start = start.min(address & !(PAGE - 1));
                    end = end.max((address + bytes + PAGE - 1) & !(PAGE - 1));
                }
            }
        }
        (start, end)
    };
    need!("t's unmap of its own image", unmap(first::IMAGE, IMAGE_AT));
    let (code, data) = (main as *const () as u64,&raw const KERNEL_IMAGE_TOLD as u64);
    if range.0 >= range.1 || code < range.0 || code >= range.1 || data < range.0 || data >= range.1 {
        fail!(
            "t read its own image's headers as loading {:#x} to {:#x}, which does not hold its own code at {code:#x} and data at {data:#x}",
            range.0,
            range.1
        );
    }
    Ok(range)
}

/// A row of BS-15 and BS-16, with what to call its children's accesses.
struct Row<'a> {
    place: u64,
    access: u64,
    ranges: &'a [(u64, u64)],
    count: u64,
    with_object: bool,
    seam: bool,
}

/// What a child of a row was to do.
struct Access(u64, u64);

impl fmt::Display for Access {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{} {:#x}", access::NAMES[(self.0 as usize).min(2)], self.1)
    }
}

/// Where a child's own instruction for the access is, as the child wrote it before making it.
struct Instruction(u64, u64);

impl fmt::Display for Instruction {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.1 {
            0 | PENDING => write!(f, "; the child did not come to write where its own instruction is"),
            at => write!(f, "; the child's own instruction that was to {} is at {at:#x}", access::NAMES[(self.0 as usize).min(2)]),
        }
    }
}

/// Runs a row: `a` makes a child for each of its addresses. Says the kinds of fault seen,
/// a bit for each.
fn probing(t: &mut T, seed: u64, row: &Row) -> Result<u64, Why> {
    let (memory, page) = t.page(role::PROBE)?;
    page.set(slot::PARAMETER + probe::SEED, seed);
    page.set(slot::PARAMETER + probe::PLACE, row.place);
    page.set(slot::PARAMETER + probe::ACCESS, row.access);
    page.set(slot::PARAMETER + probe::COUNT, row.count);
    page.set(slot::PARAMETER + probe::WITH_OBJECT, row.with_object as u64);
    page.set(slot::PARAMETER + probe::SEAM, row.seam as u64);
    page.set(INSTRUCTION_AT, PENDING);
    page.set(slot::PARAMETER + probe::RANGES, row.ranges.len() as u64);
    for (n, (start, end)) in row.ranges.iter().enumerate() {
        page.set(slot::PARAMETER + probe::RANGE + 2 * n, *start);
        page.set(slot::PARAMETER + probe::RANGE + 2 * n + 1, *end);
    }
    let (child_memory, child_at) = t.memory(1)?;
    let of_child = Page(child_at);
    t.unit(
        "a",
        PROBER_QUOTA,
        WORK_SHARE,
        &[
            Pass { handle: memory, rights: PAGE_RIGHTS },
            Pass { handle: ITSELF, rights: right::CREATE },
            Pass { handle: first::IMAGE, rights: right::READ },
            Pass { handle: child_memory, rights: PAGE_RIGHTS },
        ],
    )?;
    let done = follow(t, page)?;
    if page.get(slot::STAGE) == NOT_SET_UP {
        fail!(
            "a could not set up: its create-endpoint {}, its map of its children's page {}, its create-memory of {MAPPED_PAGES} pages {}, its map of that {}",
            status_name(page.result(10)),
            status_name(page.result(11)),
            status_name(page.result(12)),
            status_name(page.result(13))
        );
    }
    let children = page.result(0);
    if !done {
        let doing = Access(row.access, page.get(slot::CURRENT + 1));
        let child = page.get(slot::CURRENT);
        let stage = of_child.get(slot::STAGE);
        let mut why = Why::empty();
        let _ = write!(
            why,
            "a stopped waiting on its fault endpoint for child {child} of {}, which was to {doing}: ",
            row.count
        );
        let _ = match stage {
            ACCESSING => write!(
                why,
                "the child wrote that it was about to and nothing after, and in {} ms of t's running no fault message reached a, its creator",
                STALL / 1_000_000
            ),
            RETURNED => write!(why, "the access returned {:#x}, and the child's call saying so did not reach a", of_child.result(0)),
            _ => write!(why, "the child did not come to its access, and nothing reached a in {} ms of t's running", STALL / 1_000_000),
        };
        if children > 0 {
            let _ = write!(why, "; {} of the {children} children before it were not as said", page.result(1).min(children));
        }
        let _ = write!(why, "{}", Instruction(row.access, of_child.result(1)));
        return Err(why);
    }
    let wrongs = page.result(1);
    if wrongs != 0 {
        let doing = Access(row.access, page.result(3));
        let (details, id, stamp) =
            ([page.result(5), page.result(6), page.result(7), page.result(8)], page.result(14), page.result(15));
        let mut why = Why::empty();
        let _ = write!(why, "{wrongs} of {children} children were not as said; the first, child {} (unit {id}), which was to {doing}: ", page.result(2));
        let _ = match page.result(4) {
            wrong::CREATE => write!(why, "a's create-unit was refused {}", status_name(details[0])),
            wrong::RECEIVE => write!(why, "a's receive on its fault endpoint was refused {}", status_name(details[0])),
            wrong::RETURNED => write!(why, "did not fault: the access returned {:#x}", details[0]),
            wrong::MESSAGE => write!(
                why,
                "its fault message has {} bytes and {} capabilities, names unit {} and its stamp unit {stamp}, and says a fault of kind {} ({}) at {:#x}, where the kind 1 (memory) at the address aimed at was to come",
                details[0] & 0xFFFF_FFFF,
                details[0] >> 32,
                details[1],
                details[2],
                kind_name(details[2]),
                details[3]
            ),
            wrong::STATE => match details[0] {
                state if state < 1000 => write!(why, "after its fault message a reads it in state {state}, not faulted"),
                refusal => write!(why, "after its fault message a's read-unit on it was refused {}", status_name(refusal - 1000)),
            },
            wrong::NO_MAP => write!(why, "its map of what it was passed was refused {}", status_name(details[0])),
            wrong::END => write!(why, "a's end of it, faulted, was refused {}", status_name(details[0])),
            wrong::WENT_ON => write!(
                why,
                "a fault message arrived for it, but it wrote stage {} and the value {:#x}: it ran on after the access",
                details[0],
                details[1]
            ),
            wrong::SEAM => write!(
                why,
                "a's test-seam for it, a timer tick before the fetch faults, was refused {}{}",
                status_name(details[0]),
                if details[0] == Refusal::BadArgument as u64 { ": this kernel is not a build with test seams" } else { "" }
            ),
            _ => write!(why, "a call of {} bytes from unit {stamp} arrived on a's fault endpoint", details[1]),
        };
        let _ = write!(why, "{}", Instruction(row.access, page.get(INSTRUCTION_AT)));
        return Err(why);
    }
    if children != row.count {
        fail!("a made {children} children, not {}", row.count);
    }
    Ok(page.result(9))
}

/// BS-15. A child holds, besides the image and its stack, the page that tells it what to do
/// and the memory object `a` maps, mapped where `a` maps it: the addresses are outside all four.
fn bs_15(t: &mut T) -> Outcome {
    let image = own_image()?;
    println!("memory: BS-15: the image is at {:#x} to {:#x}", image.0, image.1);
    let seed = fresh_seed(t, format_args!("BS-15"))?;
    let outside = [
        image,
        (ROLE_PAGE, ROLE_PAGE + PAGE),
        (OBJECT_AT, OBJECT_AT + MAPPED_PAGES * PAGE),
        (STACK_TOP - STACK_BYTES, STACK_TOP),
    ];
    let row =
        Row { place: place::LOWER_OUTSIDE, access: access::READ, ranges: &outside, count: ADDRESSES, with_object: true, seam: false };
    probing(t, seed, &row).map(|_| ())
}

/// What of the kernel's a row's addresses lie in.
const IMAGE: usize = 0;
const MAP: usize = 1;
const NEITHER: usize = 2;

/// BS-16's rows.
const ROWS: [(&str, u64, u64, usize); 7] = [
    ("read, the kernel's image", access::READ, place::INSIDE, IMAGE),
    ("write, the kernel's image", access::WRITE, place::INSIDE, IMAGE),
    ("execute, the kernel's image", access::EXECUTE, place::INSIDE, IMAGE),
    ("read, the kernel's map of physical memory", access::READ, place::INSIDE, MAP),
    ("write, the kernel's map of physical memory", access::WRITE, place::INSIDE, MAP),
    ("read, the upper half of the address space", access::READ, place::UPPER, NEITHER),
    ("write, the upper half of the address space", access::WRITE, place::UPPER, NEITHER),
];

/// A row of BS-16. `kernel`: the ranges of the kernel's image, and of its map of physical
/// memory, as this image was told them.
fn bs_16(t: &mut T, n: usize, kernel: [&[(u64, u64)]; 2]) -> Outcome {
    let (name, access, place, which) = ROWS[n];
    let mut ranges: &[(u64, u64)] = &[];
    if which != NEITHER {
        ranges = kernel[which];
        let what = if which == IMAGE { "image" } else { "map of physical memory" };
        if ranges.is_empty() {
            fail!("the kernel reported no addresses of its {what} at boot that the test on the host could read");
        }
        if let Some((start, end)) = ranges.iter().find(|(start, end)| start >= end || *start < UPPER_START) {
            fail!("the kernel reported its {what} at {start:#x} to {end:#x}, which is not a range of the upper half");
        }
    }
    let seed = fresh_seed(t, format_args!("BS-16 [{name}]"))?;
    probing(t, seed, &Row { place, access, ranges, count: ADDRESSES, with_object: false, seam: false }).map(|_| ())
}

/// BS-69: BS-16's row of executing the kernel's image, `a` arming the seam for each child
/// before it lets the child jump. `kernel`: the ranges of the kernel's image, as told.
fn bs_69(t: &mut T, kernel: &[(u64, u64)]) -> Outcome {
    if kernel.is_empty() {
        fail!("the kernel reported no addresses of its image at boot that the test on the host could read");
    }
    if let Some((start, end)) = kernel.iter().find(|(start, end)| start >= end || *start < UPPER_START) {
        fail!("the kernel reported its image at {start:#x} to {end:#x}, which is not a range of the upper half");
    }
    let seed = fresh_seed(t, format_args!("BS-69"))?;
    let row = Row {
        place: place::INSIDE,
        access: access::EXECUTE,
        ranges: kernel,
        count: SEAM_ADDRESSES,
        with_object: false,
        seam: true,
    };
    probing(t, seed, &row).map(|_| ())
}

/// Whether this kernel has test seams: `t` arms one for a unit it makes for that and ends.
/// A kernel without them refuses the call `bad-argument` (abi::call::TEST_SEAM).
fn has_seams(t: &mut T) -> Result<bool, Why> {
    let (memory, _) = t.page(ROLE_KNOCK)?;
    let handle = t.unit("a unit to ask for a seam", QUOTA, SHARE, &[Pass { handle: memory, rights: PAGE_RIGHTS }])?;
    match test_seam(handle, seam::TICK_BEFORE_FETCH_FAULT) {
        Ok(()) => Ok(true),
        Err(Refusal::BadArgument) => Ok(false),
        Err(refusal) => fail!("t's test-seam for a unit it created was refused {}", refusal.name()),
    }
}

/// No scenario words it: between the halves lie numbers that are no address, which the
/// processor refuses without naming an address. A line of its own, which gates nothing: a
/// child reads each of 256, and each must fault with the kind instruction and the address of
/// the instruction (abi::Fault), which is the one the child wrote as its own.
fn no_address(t: &mut T) -> Outcome {
    let image = [own_image()?];
    let seed = fresh_seed(t, format_args!("numbers that are no address:"))?;
    let row =
        Row { place: place::NO_ADDRESS, access: access::READ, ranges: &image, count: NO_ADDRESSES, with_object: false, seam: false };
    probing(t, seed, &row).map(|_| ())
}

/// The code of the unit of `edge`: `mov eax, yield; syscall`, its last byte the last below
/// `USER_END`.
const EDGE_CODE: [u8; 7] = [0xB8, call::YIELD as u8, 0, 0, 0, 0x0F, 0x05];

/// No scenario words it: a unit makes a system call from the last two bytes below `USER_END`.
/// The call returns to `USER_END`, where nothing can be mapped: the unit must fault with the
/// kind memory at `USER_END`. A line of its own, which gates nothing.
///
/// The unit's image is made here: one segment, readable and executable, the last page below
/// `USER_END`, whose last bytes are `EDGE_CODE`. Says the refusal if the kernel takes no such
/// image: the check is then left out.
fn edge(t: &mut T) -> Result<Option<Refusal>, Why> {
    let (memory, at) = t.memory(2)?;
    let segment = USER_END - PAGE;
    let entry = USER_END - EDGE_CODE.len() as u64;
    let words: [(u64, u64); 12] = [
        // The header: ELF, 64 bits, the low byte first; an executable for x86-64; the entry;
        // the program headers, one of 56 bytes, right after these 64.
        (0x00, 0x0001_0102_464C_457F),
        (0x10, 0x0000_0001_003E_0002),
        (0x18, entry),
        (0x20, 0x40),
        (0x30, 0x0038_0040_0000_0000),
        (0x38, 0x0000_0000_0040_0001),
        // The segment: loaded, readable and executable; from the file's second page.
        (0x40, 0x0000_0005_0000_0001),
        (0x48, PAGE),
        (0x50, segment),
        (0x58, segment),
        (0x60, PAGE),
        (0x68, PAGE),
    ];
    // SAFETY: `t` has just mapped two pages there, readable and writable.
    unsafe {
        for (offset, word) in words {
            write_volatile((at + offset) as *mut u64, word);
        }
        write_volatile((at + 0x70) as *mut u64, PAGE);
        for (n, byte) in EDGE_CODE.iter().enumerate() {
            write_volatile((at + 2 * PAGE - EDGE_CODE.len() as u64 + n as u64) as *mut u8, *byte);
        }
    }
    let faults = t.faults()?;
    let handle = match create_faulting(memory, QUOTA, SHARE, faults.endpoint, &[]) {
        Ok(handle) => handle,
        Err(refusal) => return Ok(Some(refusal)),
    };
    t.keep_unit(handle);
    let id = match facts_of(handle) {
        Ok(facts) => facts.id,
        Err(refusal) => fail!("t's read-unit on the unit was refused {}", refusal.name()),
    };
    match t.fault_of("the unit", &faults, handle, || false)? {
        Some(arrived) => arrived.expect("the unit", id, fault::MEMORY, USER_END)?,
        None => fail!(
            "no fault message arrived for the unit, whose system call is at {:#x}: {}",
            USER_END - 2,
            became(t, handle, id)
        ),
    }
    Ok(None)
}

/// BS-17.
fn bs_17(t: &mut T) -> Outcome {
    let seed = fresh_seed(t, format_args!("BS-17"))?;
    let (memory, page) = t.page(role::ZEROS)?;
    page.set(slot::PARAMETER, seed);
    page.set(slot::PARAMETER + 1, OBJECTS);
    t.unit(
        "a",
        ZEROS_QUOTA,
        WORK_SHARE,
        &[Pass { handle: memory, rights: PAGE_RIGHTS }, Pass { handle: ITSELF, rights: right::CREATE }],
    )?;
    if !follow(t, page)? {
        fail!(
            "a did not go on with object {} of {OBJECTS}, of {} pages, in {} ms of t's running",
            page.get(slot::CURRENT),
            page.get(slot::CURRENT + 1),
            STALL / 1_000_000
        );
    }
    let (objects, read) = (page.result(0), page.result(10));
    if page.result(6) != PENDING {
        fail!(
            "{} calls of a were refused; the first: {} for object {} of {objects} was refused {}, after {read} bytes read",
            page.result(6),
            CALLS[(page.result(7) as usize).min(4)],
            page.result(9),
            status_name(page.result(8))
        );
    }
    if page.result(1) != 0 {
        fail!(
            "{} of the {read} bytes a read in {objects} new memory objects are not zero; the first: {:#x} at offset {} of object {}, of {} pages",
            page.result(1),
            page.result(4),
            page.result(3),
            page.result(2),
            page.result(5)
        );
    }
    if objects != OBJECTS || read < OBJECTS * PAGE {
        fail!("a read {read} bytes in {objects} objects, not {OBJECTS} objects");
    }
    println!("memory: BS-17: a read {read} bytes in {objects} objects");
    Ok(())
}

/// A unit of BS-18 with the scenario's quota, once it has taken all of it: the bytes taken.
fn take(t: &mut T, name: &str, fill: bool) -> Result<(u64, Page, u64), Why> {
    let (memory, page) = t.page(role::TAKE)?;
    page.set(slot::PARAMETER, if fill { 1 } else { 2 });
    let handle = t.unit(
        name,
        FILL_QUOTA,
        WORK_SHARE,
        &[Pass { handle: memory, rights: PAGE_RIGHTS }, Pass { handle: ITSELF, rights: right::READ | right::CREATE }],
    )?;
    if !follow(t, page)? {
        fail!(
            "{name} did not go on after {} bytes in {} objects, in {} ms of t's running",
            page.result(0),
            page.get(slot::COUNT),
            STALL / 1_000_000
        );
    }
    let taken = page.result(0);
    if page.result(8) != PENDING {
        fail!("{name}'s map of a memory object it created was refused {}, after {taken} bytes", status_name(page.result(8)));
    }
    expect("the create-memory of one page that ended what the unit could take", page.result(4), Refusal::OverQuota as u64)?;
    println!(
        "memory: BS-18: {name} took {taken} bytes in {} objects of its quota of {} and reads itself as holding {}",
        page.result(5),
        page.result(7),
        page.result(6)
    );
    if taken < FILL_QUOTA / 4 * 3 {
        fail!("{name} could take {taken} bytes of its quota of {FILL_QUOTA}: less than three quarters");
    }
    Ok((handle, page, taken))
}

/// BS-18. "Its whole quota": memory objects, the largest first, until one page more is
/// refused `over-quota`; what the kernel keeps for the unit is in the quota too (FS-30).
fn bs_18(t: &mut T) -> Outcome {
    let (a, _, filled) = take(t, "a", true)?;
    let id = facts_of(a).ok().map(|facts| facts.id);
    need!("t's end of a", end(a));
    if !t.wait(START_WAIT, || t.ended(a, id))? {
        fail!("t still reads a as not ended after its end of a returned");
    }
    let (_, page_b, read) = take(t, "b", false)?;
    if page_b.result(1) != 0 {
        fail!(
            "b found the pattern {} times in the {read} bytes it read; the first at offset {:#x} of them",
            page_b.result(1),
            page_b.result(2)
        );
    }
    if page_b.result(3) != 0 {
        println!("memory: BS-18: note: {} of the bytes b read are not zero, though none are the pattern", page_b.result(3));
    }
    if read < filled {
        fail!("b could read {read} bytes of its quota, fewer than the {filled} a filled of the same quota");
    }
    Ok(())
}

/// BS-19. The two map the object at different addresses.
fn bs_19(t: &mut T) -> Outcome {
    let (memory, _) = t.memory(1)?;
    let mut pages = [Page(0); 2];
    for (n, name) in ["a", "b"].iter().enumerate() {
        let (page_memory, page) = t.page(role::SHARE)?;
        page.set(slot::PARAMETER, OBJECT_AT + n as u64 * 0x10_0000);
        page.set(slot::PARAMETER + 1, SHARED[n].0);
        page.set(slot::PARAMETER + 2, SHARED[n].1);
        page.set(slot::PARAMETER + 3, SHARED[1 - n].0);
        t.unit(name, QUOTA, SHARE, &[Pass { handle: page_memory, rights: PAGE_RIGHTS }, Pass { handle: memory, rights: PAGE_RIGHTS }])?;
        pages[n] = page;
    }
    t.started(&[("a", pages[0]), ("b", pages[1])], 1)?;
    expect("a's map of the memory object for reading and writing", pages[0].result(0), 0)?;
    expect("b's map of the memory object for reading and writing", pages[1].result(0), 0)?;
    pages[0].set(slot::GO, 1);
    pages[1].set(slot::GO, 1);
    t.started(&[("a", pages[0]), ("b", pages[1])], 2)?;
    if pages[1].result(1) != SHARED[0].1 {
        fail!("b reads {:#x} at offset {}, where a wrote {:#x}", pages[1].result(1), SHARED[0].0, SHARED[0].1);
    }
    if pages[0].result(1) != SHARED[1].1 {
        fail!("a reads {:#x} at offset {}, where b wrote {:#x}", pages[0].result(1), SHARED[1].0, SHARED[1].1);
    }
    Ok(())
}

/// What became of a unit that was to fault and whose fault message did not arrive.
fn became(t: &T, handle: u64, id: u64) -> &'static str {
    match facts_of(handle) {
        Ok(UnitFacts { state: state::FAULTED, .. }) => "t reads it as faulted",
        Ok(_) if t.ended(handle, Some(id)) => "it has ended",
        Ok(_) => "t reads it as running",
        Err(_) => "it has ended",
    }
}

/// BS-20.
fn bs_20(t: &mut T) -> Outcome {
    let (memory, at) = t.memory(1)?;
    // SAFETY: `t` has just mapped the memory object there, writable.
    unsafe { write_volatile(at as *mut u8, AS_IT_WAS as u8) };
    let faults = t.faults()?;
    let (memory_b, page_b) = t.page(role::LOOKS)?;
    t.unit("b", QUOTA, SHARE, &[Pass { handle: memory_b, rights: PAGE_RIGHTS }, Pass { handle: memory, rights: PAGE_RIGHTS }])?;
    t.started(&[("b", page_b)], 1)?;
    expect("b's map for reading and writing", page_b.result(0), 0)?;
    let (memory_a, page_a) = t.page(role::WRITES)?;
    let (a, id) = t.unit_faulting(
        "a",
        QUOTA,
        SHARE,
        &faults,
        &[Pass { handle: memory_a, rights: PAGE_RIGHTS }, Pass { handle: memory, rights: right::READ | right::MAP }],
    )?;
    t.started(&[("a", page_a)], ACCESSING)?;
    expect("a's map for writing, without the right write", page_a.result(0), Refusal::NoRight as u64)?;
    expect("a's map for reading", page_a.result(1), 0)?;
    if page_a.result(2) != AS_IT_WAS {
        fail!("a reads {:#x} at offset 0 through its mapping, where t wrote {AS_IT_WAS:#x}", page_a.result(2));
    }
    let arrived = t.fault_of("a", &faults, a, || page_a.get(slot::STAGE) >= RETURNED)?;
    if page_a.get(slot::STAGE) >= RETURNED {
        fail!("a's write to offset 0 through a mapping for reading did not fault: a reads {:#x} there after it", page_a.result(3));
    }
    let Some(arrived) = arrived else {
        fail!("a's write to offset 0 did not return, and {}, but no fault message waited on the endpoint t named for a's faults", became(t, a, id));
    };
    arrived.expect("a", id, fault::MEMORY, OBJECT_AT)?;
    page_b.set(slot::GO, 1);
    t.started(&[("b", page_b)], 2)?;
    // SAFETY: `t` maps the memory object there.
    let seen = unsafe { read_volatile(at as *const u8) } as u64;
    if page_b.result(2) != AS_IT_WAS || page_b.result(1) != AS_IT_WAS || seen != AS_IT_WAS {
        fail!(
            "offset 0 was {AS_IT_WAS:#x}; b read {:#x} before a's write and {:#x} after it, and t reads {seen:#x}",
            page_b.result(1),
            page_b.result(2)
        );
    }
    Ok(())
}

/// BS-21. `a` passes the capability it derived to `b` in a call.
fn bs_21(t: &mut T) -> Outcome {
    let (memory, at) = t.memory(1)?;
    // SAFETY: `t` has just mapped the memory object there, writable.
    unsafe { write_volatile((at + READ_OFFSET) as *mut u8, READ_BYTE as u8) };
    let between = t.endpoint()?;
    let faults = t.faults()?;
    let (memory_a, page_a) = t.page(role::REVOKES)?;
    let (memory_b, page_b) = t.page(role::MAPPED)?;
    let (b, id) = t.unit_faulting(
        "b",
        QUOTA,
        SHARE,
        &faults,
        &[Pass { handle: memory_b, rights: PAGE_RIGHTS }, Pass { handle: between, rights: right::RECEIVE }],
    )?;
    t.unit(
        "a",
        QUOTA,
        SHARE,
        &[
            Pass { handle: memory_a, rights: PAGE_RIGHTS },
            Pass { handle: between, rights: right::CALL },
            Pass { handle: memory, rights: PAGE_RIGHTS },
        ],
    )?;
    t.started(&[("a", page_a), ("b", page_b)], 1)?;
    expect("a's derivation with read and map", page_a.result(0), 0)?;
    expect("a's call passing the capability it derived to b", page_a.result(1), 0)?;
    expect("b's receive", page_b.result(0), 0)?;
    if page_b.result(1) != 1 {
        fail!("b received {} capabilities, not 1", page_b.result(1));
    }
    expect("b's map through the capability a derived for it", page_b.result(2), 0)?;
    if page_b.result(3) != READ_BYTE {
        fail!("before the revoke b reads {:#x} at offset {READ_OFFSET:#x} of its mapping, where t wrote {READ_BYTE:#x}", page_b.result(3));
    }
    page_a.set(slot::GO, 1);
    t.started(&[("a", page_a)], 2)?;
    expect("a's revoke of the capability it derived", page_a.result(2), 0)?;
    page_b.set(slot::GO, 1);
    t.started(&[("b", page_b)], 3)?;
    let arrived = t.fault_of("b", &faults, b, || page_b.get(slot::STAGE) >= 4)?;
    if page_b.get(slot::STAGE) >= 4 {
        fail!("after a's revoke returned, b's read of the mapping did not fault: it read {:#x}", page_b.result(4));
    }
    let Some(arrived) = arrived else {
        fail!("b's read of the mapping after a's revoke did not return, and {}, but no fault message waited on the endpoint t named for b's faults", became(t, b, id));
    };
    arrived.expect("b", id, fault::MEMORY, OBJECT_AT + READ_OFFSET)
}

fn test(own: UnitFacts) -> ! {
    set_console(first::CONSOLE);
    if told(2) != TOLD {
        // The boot in which the host reads what the kernel reports: nothing is run.
        println!("memory: not told the kernel's addresses");
        exit()
    }
    let mut kernel = [(0u64, 0u64); TOLD_RANGES];
    let ranges = (told(3) as usize).min(TOLD_RANGES);
    for (n, range) in kernel[..ranges].iter_mut().enumerate() {
        *range = (told(4 + 2 * n), told(5 + 2 * n));
        println!("memory: told the kernel's image: {:#x} to {:#x}", range.0, range.1);
    }
    let map = [(told(TOLD_MAP + 1), told(TOLD_MAP + 2))];
    let maps = (told(TOLD_MAP) as usize).min(1);
    if maps == 1 {
        println!("memory: told the kernel's map of physical memory: {:#x} to {:#x}", map[0].0, map[0].1);
    }
    if ranges == 0 {
        println!("memory: told that the kernel reported no addresses of its image");
    }
    if maps == 0 {
        println!("memory: told that the kernel reported no addresses of its map of physical memory");
    }
    let mut t = T::new(own.id);
    let seams = has_seams(&mut t);
    t.clean();
    match seams {
        Ok(false) => println!("memory: a kernel without test seams: every scenario but BS-69"),
        Ok(true) => {
            // The boot for the scenarios that need a seam: they alone are run.
            println!("memory: a kernel with test seams: BS-69 alone");
            let outcome = bs_69(&mut t, &kernel[..ranges]);
            t.clean();
            match outcome {
                Ok(()) => println!("BS-69: passed"),
                Err(why) => println!("BS-69: FAILED: {why}"),
            }
            println!("memory: done");
            exit()
        }
        Err(why) => println!("memory: whether the kernel has test seams is not known: {why}"),
    }
    // Those with much to do come last.
    let scenarios: [(u64, fn(&mut T) -> Outcome); 6] =
        [(19, bs_19), (20, bs_20), (21, bs_21), (17, bs_17), (18, bs_18), (15, bs_15)];
    for (number, scenario) in scenarios {
        let outcome = scenario(&mut t);
        t.clean();
        match outcome {
            Ok(()) => println!("BS-{number}: passed"),
            Err(why) => println!("BS-{number}: FAILED: {why}"),
        }
    }
    for (n, (name, _, _, _)) in ROWS.iter().enumerate() {
        let outcome = bs_16(&mut t, n, [&kernel[..ranges], &map[..maps]]);
        t.clean();
        match outcome {
            Ok(()) => println!("BS-16 [{name}]: passed"),
            Err(why) => println!("BS-16 [{name}]: FAILED: {why}"),
        }
    }
    let outcome = no_address(&mut t);
    t.clean();
    match outcome {
        Ok(()) => println!("memory: numbers that are no address: passed"),
        Err(why) => println!("memory: numbers that are no address: FAILED: {why}"),
    }
    let outcome = edge(&mut t);
    t.clean();
    match outcome {
        Ok(None) => println!("memory: a system call from the last bytes below the end of a unit's addresses: passed"),
        Ok(Some(refusal)) => println!(
            "memory: a system call from the last bytes below the end of a unit's addresses: left out: create-unit with an image whose segment ends there was refused {}",
            refusal.name()
        ),
        Err(why) => {
            println!("memory: a system call from the last bytes below the end of a unit's addresses: FAILED: {why}")
        }
    }
    println!("memory: done");
    exit()
}
