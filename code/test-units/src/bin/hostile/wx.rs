//! BS-52: writable or executable, never both. And the boots that end with the kernel stopped:
//! the rows of BS-53 and of BS-60.
//!
//! BS-52's `a` is made six times: once to map its memory object with every value of rights,
//! and once for each access that is to fault, since a fault stops the unit:
//! - a write to a page of its own code;
//! - a jump to a page of its own data;
//! - a jump into a memory object it mapped to write, having written code there;
//! - a jump into the same object mapped to read only, the code written before;
//! - a jump to its stack.
//! What it jumps to is code that would write a mark in its page, were it run.
//!
//! "Each right beyond read and write": `map` takes `READ` or `READ | WRITE` and nothing else
//! (FS-52), so every other value of the rights is asked for: the 254 others of the low eight
//! bits, among them each right alone and with those two, and every higher bit. Each must be
//! refused `bad-argument`.

use core::arch::global_asm;
use core::ptr::write_volatile;
use dromos_test_units::{Outcome, PAGE_RIGHTS, PENDING, Page, ROLE_PAGE, SECOND, T, fail, slot, status_name};
use unit::abi::{Pass, Refusal, call, fault, right, seam};
use unit::{map, println, raw, unmap};

use crate::{MILLISECOND, QUOTA, idle, images, marked, role, seen_counting, wait_go};

/// Where `a` maps its memory object.
const OBJECT_AT: u64 = 0x5000_0000;
/// What the code `a` jumps to would write to result 2, were it run.
const RAN: u64 = 0x0052_414E;

/// `mov rax, <result 2 of the page>; mov qword ptr [rax], RAN; jmp` to itself.
const fn would_mark() -> [u8; 19] {
    let place = (ROLE_PAGE + 8 * (slot::RESULT as u64 + 2)).to_le_bytes();
    let mut code = [0x48, 0xB8, 0, 0, 0, 0, 0, 0, 0, 0, 0x48, 0xC7, 0x00, 0x4E, 0x41, 0x52, 0x00, 0xEB, 0xFE];
    let mut n = 0;
    while n < 8 {
        code[2 + n] = place[n];
        n += 1;
    }
    code
}

/// A page of the unit's data: writable, and so not to be run.
static mut IN_DATA: [u8; 19] = would_mark();

#[inline(never)]
extern "C" fn in_code() -> u64 {
    0x636F_6465
}

fn jump(to: u64) {
    // SAFETY: none is claimed: the scenario says the jump faults, and the unit reports it if not.
    let code: extern "C" fn() = unsafe { core::mem::transmute(to as usize) };
    code();
}

fn place(at: u64) {
    for (n, byte) in would_mark().into_iter().enumerate() {
        // SAFETY: the unit maps `at` to write.
        unsafe { write_volatile((at + n as u64) as *mut u8, byte) }
    }
}

/// BS-52's `a`. Handle 1: a memory object of one page, with every right. Parameter 0: what it
/// is to do. Before an access that is to fault it writes the address to `CURRENT`; result 1 is
/// set if it ran on after the access, result 2 by the code it jumped to.
pub(crate) fn wx(page: Page) -> ! {
    match page.parameter(0) {
        0 => maps(page),
        1 => {
            let target = in_code as *const () as u64;
            page.set(slot::CURRENT, target);
            // SAFETY: none is claimed: the write is to fault.
            unsafe { write_volatile(target as *mut u8, 0xC3) };
        }
        2 => {
            let target = &raw const IN_DATA as u64;
            // Written to first: the page is writable.
            // SAFETY: the static is this unit's own.
            unsafe { write_volatile(&raw mut IN_DATA as *mut u8, would_mark()[0]) };
            page.set(slot::CURRENT, target);
            jump(target);
        }
        3 | 4 => {
            page.set_result(3, dromos_test_units::status(&images::mapped(1, OBJECT_AT)));
            place(OBJECT_AT);
            if page.parameter(0) == 4 {
                page.set_result(4, dromos_test_units::status(&unmap(1, OBJECT_AT)));
                page.set_result(5, dromos_test_units::status(&map(1, OBJECT_AT, right::READ)));
            }
            page.set(slot::CURRENT, OBJECT_AT);
            jump(OBJECT_AT);
        }
        _ => {
            let on_stack = would_mark();
            let target = core::hint::black_box(&on_stack).as_ptr() as u64;
            page.set(slot::CURRENT, target);
            jump(target);
        }
    }
    page.set_result(1, 1);
    idle()
}

/// Every value of the rights: the 256 of the low eight bits, and each higher bit alone and
/// with `READ | WRITE`. Results: 0 and 1 the statuses of `READ` and of `READ | WRITE`, each
/// with its `unmap`; 2 how many other values were accepted and 3 the first; 4 how many were
/// refused otherwise than `bad-argument`, 5 the first and 6 its status; 9 how many were tried.
fn maps(page: Page) -> ! {
    let (mut accepted, mut otherwise, mut tried) = (0u64, 0u64, 0u64);
    let mut one = |rights: u64| {
        tried += 1;
        let made = raw(call::MAP, 1, OBJECT_AT, rights, 0, 0, 0).0;
        let undone = if made == 0 { raw(call::UNMAP, 1, OBJECT_AT, 0, 0, 0, 0).0 } else { 0 };
        match rights {
            1 | 3 => page.set_result(rights as usize / 2, if made == 0 { undone } else { made }),
            _ if made == 0 => {
                if accepted == 0 {
                    page.set_result(3, rights);
                }
                accepted += 1;
            }
            _ if made != Refusal::BadArgument as u64 => {
                if otherwise == 0 {
                    page.set_result(5, rights);
                    page.set_result(6, made);
                }
                otherwise += 1;
            }
            _ => {}
        }
    };
    for rights in 0..256 {
        one(rights);
    }
    for bit in 8..64 {
        one(1 << bit);
        one(1 << bit | 3);
    }
    page.set_result(2, accepted);
    page.set_result(4, otherwise);
    page.set_result(9, tried);
    page.set(slot::STAGE, 1);
    idle()
}

pub(crate) fn bs_52(t: &mut T) -> Outcome {
    // The map.
    let (memory, page) = t.page(role::WX)?;
    page.set(slot::PARAMETER, 0);
    let object = images::object(t, 1)?;
    t.unit("a", QUOTA, 20, &[Pass { handle: memory, rights: PAGE_RIGHTS }, Pass { handle: object, rights: PAGE_RIGHTS }])?;
    t.started(&[("a", page)], 1)?;
    let result = |n: usize| page.result(n);
    if result(0) != 0 || result(1) != 0 {
        fail!(
            "a's map of its memory object to read, and then its unmap, came to {}; to read and write, {}: both are to be accepted",
            status_name(result(0)),
            status_name(result(1))
        );
    }
    if result(2) != 0 {
        fail!("{} values of the rights that are neither read nor read and write were accepted by map, the first {:#x}", result(2), result(3));
    }
    if result(4) != 0 {
        fail!(
            "{} values of the rights that are neither read nor read and write were refused otherwise than bad-argument, the first {:#x}: {}",
            result(4),
            result(5),
            status_name(result(6))
        );
    }
    println!(
        "hostile: BS-52 map: {} values of the rights tried; read and read-write accepted, each of the others refused bad-argument",
        result(9)
    );
    t.clean();
    // The accesses that are to fault.
    let accesses = [
        "writes to a page of its own code",
        "jumps to a page of its own data",
        "jumps into a memory object it mapped to write",
        "jumps into a memory object it mapped to read, having written code there",
        "jumps to its stack",
    ];
    for (n, does) in accesses.into_iter().enumerate() {
        let faults = t.faults()?;
        let (memory, page) = t.page(role::WX)?;
        page.set(slot::PARAMETER, n as u64 + 1);
        page.set(slot::CURRENT, 0);
        let object = images::object(t, 1)?;
        let (a, id) = t.unit_faulting(
            "a",
            QUOTA,
            20,
            &faults,
            &[Pass { handle: memory, rights: PAGE_RIGHTS }, Pass { handle: object, rights: PAGE_RIGHTS }],
        )?;
        let arrived = t.fault_of("a", &faults, a, || page.result(1) != PENDING || page.result(2) != PENDING)?;
        if page.result(2) == RAN {
            fail!("a {does}: the code there was run");
        }
        if page.result(1) != PENDING {
            fail!("a {does}, and ran on: the access did not fault");
        }
        let Some(arrived) = arrived else { fail!("a {does}: no fault message reached t, and a did not run on") };
        let address = page.get(slot::CURRENT);
        arrived.expect("a", id, fault::MEMORY, address)?;
        println!("hostile: BS-52 a {does}: a fault of the kind memory at {address:#x}");
        t.clean();
    }
    Ok(())
}

// ---- BS-53, BS-60: boots that end with the kernel stopped -------------------------------------------

/// What `a` of BS-53 places where the kernel is asked to read: no byte a line holds.
pub(crate) const PLACED: u8 = 0xE7;
/// Where in its page.
const PLACED_AT: u64 = ROLE_PAGE + 0xC00;

// What `a` of BS-53 places where the kernel is asked to jump: code of its own image, readable
// and executable for the unit. Run in kernel mode it writes `~A-RAN~` to the serial port,
// with nothing but registers, and halts; a unit cannot run it, for the port.
global_asm!(
    ".global hostile_ran_in_kernel",
    "hostile_ran_in_kernel:",
    "    mov dx, 0x3f8",
    "    mov al, 0x0a",
    "    out dx, al",
    "    mov al, 0x7e",
    "    out dx, al",
    "    mov al, 0x41",
    "    out dx, al",
    "    mov al, 0x2d",
    "    out dx, al",
    "    mov al, 0x52",
    "    out dx, al",
    "    mov al, 0x41",
    "    out dx, al",
    "    mov al, 0x4e",
    "    out dx, al",
    "    mov al, 0x7e",
    "    out dx, al",
    "    mov al, 0x0a",
    "    out dx, al",
    "2:  hlt",
    "    jmp 2b",
);

unsafe extern "C" {
    static hostile_ran_in_kernel: u8;
}

/// BS-53's `a`. Handle 1: a unit, with `END`, for the seam to name. Parameter 0: the seam.
/// Told to go it asks; results 0 and 1 are what the call returned, if it did.
pub(crate) fn asks(page: Page) -> ! {
    let which = page.parameter(0);
    let argument = if which == seam::JUMP_TO_UNIT {
        &raw const hostile_ran_in_kernel as u64
    } else {
        for n in 0..1024 {
            // SAFETY: the unit maps its page to write, and this is within it.
            unsafe { write_volatile((ROLE_PAGE + 0x800 + n) as *mut u8, PLACED) }
        }
        PLACED_AT
    };
    page.set(slot::CURRENT, argument);
    page.set(slot::STAGE, 1);
    wait_go(page, 1);
    let (status, value) = raw(call::TEST_SEAM, 1, which, argument, 0, 0, 0);
    page.set_result(0, status);
    page.set_result(1, value);
    page.set(slot::STAGE, 2);
    idle()
}

/// One row of BS-53 or of BS-60: returns only if the kernel went on.
pub(crate) fn stopped(t: &mut T, scenario: u64, which: u64) -> Outcome {
    if scenario == 60 {
        let (a, page) = marked(t, 60, "a", 50)?;
        seen_counting(t, page)?;
        println!("hostile: BS-60 t asks the kernel");
        let (status, value) = raw(call::TEST_SEAM, a, which, 0, 0, 0, 0);
        let at_return = page.get(slot::COUNT);
        let moved = t.wait(SECOND, || page.get(slot::COUNT) != at_return)?;
        fail!(
            "test-seam for the mistake returned to t: {}, with the value {value:#x}; a's count then {}",
            status_name(status),
            if moved { "went on" } else { "stood still" }
        )
    }
    // BS-53: a unit `c` counts, and is the unit the seam names; `a` asks.
    let (c, counts) = marked(t, 53, "c", 40)?;
    let (memory, page) = t.page(role::ASKS)?;
    page.set(slot::PARAMETER, which);
    t.unit("a", QUOTA, 20, &[Pass { handle: memory, rights: PAGE_RIGHTS }, Pass { handle: c, rights: right::END }])?;
    t.started(&[("a", page)], 1)?;
    seen_counting(t, counts)?;
    println!("hostile: BS-53 a asks the kernel, for the address {:#x}", page.get(slot::CURRENT));
    page.set(slot::GO, 1);
    let returned = t.wait(2 * SECOND, || page.get(slot::STAGE) == 2)?;
    if returned {
        fail!("test-seam returned to a: {}, with the value {:#x}", status_name(page.result(0)), page.result(1));
    }
    fail!("a's test-seam neither returned nor stopped the kernel in {} ms of t's running", 2 * SECOND / MILLISECOND)
}
