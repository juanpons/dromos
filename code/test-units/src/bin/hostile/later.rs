//! BS-81 and BS-82: what follows from a kernel that does long work in steps.
//!
//! BS-81. `b` makes 1,000 units from an image `t` wrote by hand, each of which maps a memory
//! object `t` maps too and counts in a word of its own there. A share is a whole number of
//! percent and a unit's comes out of its creator's, so not all of a thousand can have one: the
//! first 40 have a share of 1 and count; the rest have none, and exist. `a`, made by `t` and
//! passed `b` with the right `end`, calls `end` on it. `t` yields until it reads `b` as ended,
//! which it is from the first step of `a`'s call, and then ends `a`: if `a`'s call had not
//! returned by then, it was under way. If it had, all is made again, up to five times.
//! Then the 40 counts must stand still within 5 s, by the processor's clock, and once `t` has
//! ended `b` itself and dropped what it held, `t` reads its quota given, its memory held, its
//! share and its units as before `b` was made.
//!
//! BS-82. `a` creates a memory object and, for the row, derives 65 capabilities from the
//! one it got, or maps it, 257 pages long. It moves that capability in a call to a unit that
//! receives: refused `too-large`. Then the capability derives, every one of the 65 still
//! derives, and the first and the last of the 257 pages are still there to write and read.
//! And one step less: with one derivation dropped, or with an object of 256 pages, the move
//! is delivered, and `a`'s handle then names nothing.

use core::ptr::{read_volatile, write_volatile};
use dromos_test_units::{Outcome, PAGE_RIGHTS, PENDING, Page, SECOND, START_WAIT, T, facts_of, fail, need, slot, status, status_name};
use unit::abi::{ITSELF, MOVE, NO_HANDLE, PAGE, Pass, Refusal, first, right};
use unit::{create_memory, derive, drop_capability, end, println, unmap, yield_now};

use crate::images::{self, TEXT_OFFSET};
use crate::{KIB, MIB, MILLISECOND, Make, QUOTA, calibrate, idle, make, poll, rdtsc, role, wait_go};

/// How many units are below `b`, and how many of them have a share and count.
const BELOW: u64 = 1_000;
const COUNTING: u64 = 40;
/// Within how long the counts must stand still, in milliseconds that pass. Fixed by the scenario.
const WITHIN: u64 = 5_000;
/// Where `b` maps the image it changes for each unit, and where a unit below it counts.
const IMAGE_AT: u64 = 0x5000_0000;
const COUNTS_AT: u64 = 0x4000_0000;

/// `map(0, COUNTS_AT, read | write); mov rbx, <the unit's word>; inc qword ptr [rbx]` for good.
fn counting_code(index: u64) -> [u8; 34] {
    let mut code = [
        0xB8, 7, 0, 0, 0, 0x31, 0xFF, 0xBE, 0, 0, 0, 0x40, 0xBA, 3, 0, 0, 0, 0x0F, 0x05, 0x48, 0xBB, 0, 0, 0, 0, 0, 0, 0, 0,
        0x48, 0xFF, 0x03, 0xEB, 0xFB,
    ];
    code[21..29].copy_from_slice(&(COUNTS_AT + 8 * index).to_le_bytes());
    code
}

/// BS-81's `b`. Handles: 1 the image, to write; 2 the memory the units count in. It makes
/// parameter 0 units, the first parameter 1 of them with a share of 1. Results: 0 how many it
/// made, 1 the quota of each, 2 the refusal that stopped it.
pub(crate) fn makes_counting(page: Page) -> ! {
    page.set_result(2, 0);
    let mut made = 0u64;
    if images::mapped(1, IMAGE_AT).is_ok() {
        let mut quota = 48 * KIB;
        let mut roomy = false;
        while made < page.parameter(0) {
            for (n, byte) in counting_code(made).into_iter().enumerate() {
                // SAFETY: the image is mapped at `IMAGE_AT` to write, and the code is in its second page.
                unsafe { write_volatile((IMAGE_AT + TEXT_OFFSET + n as u64) as *mut u8, byte) }
            }
            let share = (made < page.parameter(1)) as u64;
            match make(&Make { image: 1, ..Make::plain(quota, share) }, &[Pass { handle: 2, rights: PAGE_RIGHTS }]) {
                // The least quota makes a unit, and leaves it none to map with: the first is
                // made again with six pages more, for the tables its mapping takes.
                Ok(unit) if made == 0 && !roomy => {
                    let _ = end(unit);
                    let _ = drop_capability(unit);
                    quota += 6 * PAGE;
                    roomy = true;
                }
                Ok(_) => made += 1,
                Err(Refusal::OverQuota) if made == 0 && quota < 4 * MIB => quota += PAGE,
                Err(refusal) => {
                    page.set_result(2, refusal as u64);
                    break;
                }
            }
        }
        page.set_result(1, quota);
    }
    page.set_result(0, made);
    page.set(slot::STAGE, 1);
    idle()
}

/// BS-81's `a`. Handle 1: `b`, with `end`. Told to go it calls `end`: result 0, should the call return.
pub(crate) fn ends_other(page: Page) -> ! {
    page.set(slot::STAGE, 1);
    wait_go(page, 1);
    page.set(slot::STAGE, 2);
    page.set_result(0, status(&end(1)));
    page.set(slot::STAGE, 3);
    idle()
}

pub(crate) fn bs_81(t: &mut T) -> Outcome {
    let rate = calibrate(t)?;
    let image = images::image(t, 4 * PAGE, &counting_code(0))?;
    let (counts, counts_at) = t.memory(2)?;
    let count = |n: u64| {
        // SAFETY: `t` maps the two pages at `counts_at`, and `n` is below 1,000.
        unsafe { read_volatile((counts_at + 8 * n) as *const u64) }
    };
    let (b_memory, b_page) = t.page(role::MAKES_COUNTING)?;
    let (a_memory, a_page) = t.page(role::ENDS_OTHER)?;
    b_page.set(slot::PARAMETER, BELOW);
    b_page.set(slot::PARAMETER + 1, COUNTING);
    let before = need!("t's read-unit on itself", facts_of(first::SELF));
    let as_before = || matches!(facts_of(first::SELF), Ok(now) if now.given == before.given && now.held == before.held && now.share == before.share && now.created == before.created);
    for attempt in 1..=5 {
        b_page.set(slot::STAGE, 0);
        a_page.set(slot::STAGE, 0);
        a_page.set(slot::GO, 0);
        a_page.set_result(0, PENDING);
        let b = match make(
            &Make::plain(192 * MIB, COUNTING + 5),
            &[
                Pass { handle: b_memory, rights: PAGE_RIGHTS },
                Pass { handle: image.handle, rights: PAGE_RIGHTS },
                Pass { handle: counts, rights: PAGE_RIGHTS },
            ],
        ) {
            Ok(b) => b,
            Err(refusal) => fail!("create-unit for b was refused {}", refusal.name()),
        };
        let a = make(&Make::plain(QUOTA, 5), &[Pass { handle: a_memory, rights: PAGE_RIGHTS }, Pass { handle: b, rights: right::END }]);
        let outcome = (|| {
            let a = match a {
                Ok(a) => a,
                Err(refusal) => fail!("create-unit for a was refused {}", refusal.name()),
            };
            if !poll(t, 30 * SECOND, || b_page.get(slot::STAGE) == 1)? || b_page.result(0) != BELOW {
                fail!("b made {} units of {BELOW}, and was stopped by {}", b_page.result(0), status_name(b_page.result(2)));
            }
            t.started(&[("a", a_page)], 1)?;
            // The units with a share count.
            for _ in 0..2 {
                let mut was = [0u64; COUNTING as usize];
                for n in 0..COUNTING {
                    was[n as usize] = count(n);
                }
                if !poll(t, START_WAIT, || (0..COUNTING).all(|n| count(n) != was[n as usize]))? {
                    let still = (0..COUNTING).filter(|&n| count(n) == was[n as usize]).count();
                    fail!("{still} of the {COUNTING} units below b that have a share do not count: the first three stand at {}, {} and {}; t reads b with a share of {} and {} units", count(0), count(1), count(2), facts_of(b).map(|facts| facts.share).unwrap_or(999), facts_of(b).map(|facts| facts.created).unwrap_or(999));
                }
            }
            // `a` calls end; `t` ends `a` when it reads `b` as ended, which is while the call is under way.
            a_page.set(slot::GO, 1);
            while a_page.get(slot::STAGE) != 3 && !matches!(facts_of(b), Err(Refusal::Ended)) {
                yield_now();
            }
            let returned = a_page.get(slot::STAGE) == 3;
            let ended = end(a);
            let began = rdtsc();
            if returned || a_page.get(slot::STAGE) == 3 {
                return Ok(false);
            }
            if let Err(refusal) = ended {
                fail!("t's end of a, while a's call was under way, was refused {}", refusal.name());
            }
            // The counts stand still: twice the same, 100 ms of t's running apart.
            let mut moving = 0;
            let stood = loop {
                let mut was = [0u64; COUNTING as usize];
                for n in 0..COUNTING {
                    was[n as usize] = count(n);
                }
                let at = rdtsc();
                t.wait(100 * MILLISECOND, || false)?;
                if (0..COUNTING).all(|n| count(n) == was[n as usize]) {
                    break Some((at - began) / rate);
                }
                if (rdtsc() - began) / rate > WITHIN + 1_000 {
                    moving = (0..COUNTING).filter(|&n| count(n) != was[n as usize]).count();
                    break None;
                }
            };
            let Some(stood) = stood else {
                fail!(
                    "{} ms after t ended a, while a's end of b was under way, {moving} of the {COUNTING} units below b that have a share still count; t reads b as {}",
                    (rdtsc() - began) / rate,
                    crate::state_name(b)
                )
            };
            if stood > WITHIN {
                fail!("the units below b counted on for {stood} ms after t ended a, more than {WITHIN}");
            }
            if a_page.get(slot::STAGE) == 3 {
                fail!("a, which t ended, ran on: its call returned {}", status_name(a_page.result(0)));
            }
            println!("hostile: BS-81 attempt {attempt}: t ended a while its end of b was under way; the {COUNTING} counts stood still {stood} ms later; b had made {BELOW} units with a quota of {} each", b_page.result(1));
            Ok(true)
        })();
        // Once `t` has ended `b`: what `t` reads of itself.
        if let Ok(a) = a {
            let _ = end(a);
            let _ = drop_capability(a);
        }
        let ended = end(b);
        let _ = drop_capability(b);
        let under_way = outcome?;
        if !matches!(ended, Ok(()) | Err(Refusal::Ended)) {
            fail!("t's end of b was refused {}", status_name(status(&ended)));
        }
        if !poll(t, 5 * SECOND, as_before)? {
            let now = need!("t's read-unit on itself", facts_of(first::SELF));
            fail!(
                "once t has ended b, t reads {} bytes of quota given, {} held, a share of {} and {} units; before b was made, {}, {}, {} and {}",
                now.given,
                now.held,
                now.share,
                now.created,
                before.given,
                before.held,
                before.share,
                before.created
            );
        }
        if under_way {
            return Ok(());
        }
        println!("hostile: BS-81 attempt {attempt}: a's call had returned before t could end a; made again");
    }
    fail!("in five attempts a's end of b returned before t read b as ended: the call was never under way when t looked")
}

// ---- BS-82 -------------------------------------------------------------------------------------

const DERIVED: usize = 65;
const PAGES: u64 = 257;
const OBJECT_AT: u64 = 0x10_0000_0000;

/// A call to handle 1 that moves `handle`: its status.
fn moves(handle: u64) -> u64 {
    let mut answer = [0u64; 1];
    status(&dromos_test_units::call_numbers(1, &[0], &[handle | MOVE], &mut answer))
}

fn touched(at: u64, value: u64) -> bool {
    // SAFETY: the unit maps the object at `OBJECT_AT`, to write, and `at` is within it.
    unsafe {
        write_volatile(at as *mut u64, value);
        read_volatile(at as *const u64) == value
    }
}

/// BS-82's `a`. Handles: 1 an endpoint a unit receives on, 2 itself. Parameter 0: the row.
/// Results: 0 the status of the move that is to be refused; 1 how many of what hangs from the
/// capability still works afterwards, and 2 a `derive` from the capability itself; 3 the
/// status of the move with one less, and 4 what a `derive` from the handle then returns;
/// 5 the first call of the set-up that was refused, counted from 1, and 6 its status.
pub(crate) fn moves_large(page: Page) -> ! {
    let failed = |step: u64, refused: u64| -> ! {
        page.set_result(5, step);
        page.set_result(6, refused);
        page.set(slot::STAGE, 9);
        idle()
    };
    if page.parameter(0) == 0 {
        let Ok(source) = create_memory(2, 1) else { failed(1, 0) };
        let mut derived = [NO_HANDLE; DERIVED];
        for one in derived.iter_mut() {
            match derive(source, right::READ) {
                Ok(handle) => *one = handle,
                Err(refusal) => failed(2, refusal as u64),
            }
        }
        page.set_result(0, moves(source));
        page.set_result(1, derived.iter().filter(|&&handle| derive(handle, 0).and_then(drop_capability).is_ok()).count() as u64);
        page.set_result(2, status(&derive(source, right::READ).and_then(drop_capability)));
        if let Err(refusal) = drop_capability(derived[0]) {
            failed(3, refusal as u64);
        }
        page.set_result(3, moves(source));
        page.set_result(4, status(&derive(source, 0)));
    } else {
        let Ok(source) = create_memory(2, PAGES) else { failed(1, 0) };
        if let Err(refusal) = images::mapped(source, OBJECT_AT) {
            failed(2, refusal as u64);
        }
        page.set_result(0, moves(source));
        let last = OBJECT_AT + (PAGES - 1) * PAGE;
        // After a refused move the pages are there; were they not, the unit would fault here.
        page.set_result(1, touched(OBJECT_AT, 0x82) as u64 + touched(last, 0x8282) as u64);
        page.set_result(2, status(&derive(source, right::READ).and_then(drop_capability)));
        // One page less: another object, since an object's size is its own.
        let _ = unmap(source, OBJECT_AT);
        let _ = drop_capability(source);
        let Ok(smaller) = create_memory(2, PAGES - 1) else { failed(3, 0) };
        if let Err(refusal) = images::mapped(smaller, OBJECT_AT) {
            failed(4, refusal as u64);
        }
        page.set_result(3, moves(smaller));
        page.set_result(4, status(&derive(smaller, 0)));
    }
    page.set(slot::STAGE, 1);
    idle()
}

pub(crate) fn bs_82(t: &mut T, row: u64) -> Outcome {
    let endpoint = t.endpoint()?;
    let (b_memory, b_page) = t.page(role::SERVES)?;
    t.unit("b", QUOTA, 10, &[Pass { handle: b_memory, rights: PAGE_RIGHTS }, Pass { handle: endpoint, rights: right::RECEIVE }])?;
    let (memory, page) = t.page(role::MOVES_LARGE)?;
    page.set(slot::PARAMETER, row);
    let a = t.unit(
        "a",
        8 * MIB,
        20,
        &[
            Pass { handle: memory, rights: PAGE_RIGHTS },
            Pass { handle: endpoint, rights: right::CALL },
            Pass { handle: ITSELF, rights: right::READ | right::CREATE },
        ],
    )?;
    t.started(&[("b", b_page)], 1)?;
    if !poll(t, 5 * SECOND, || page.get(slot::STAGE) != 0 || crate::state_name(a) != "running")? || page.get(slot::STAGE) != 1 {
        fail!(
            "a did not come to the end: t reads it as {}, at stage {}; of its set-up, call {} was refused {}; its move returned {}",
            crate::state_name(a),
            page.get(slot::STAGE),
            page.result(5),
            status_name(page.result(6)),
            status_name(page.result(0))
        );
    }
    let hangs = if row == 0 { DERIVED as u64 } else { 2 };
    let what = if row == 0 { "capabilities derived from it" } else { "pages, the first and the last of those mapped through it" };
    if page.result(0) != Refusal::TooLarge as u64 {
        fail!("a's call that moves the capability was {}, not refused too-large", status_name(page.result(0)));
    }
    if page.result(1) != hangs || page.result(2) != 0 {
        fail!(
            "after the refused move {} of the {hangs} {what} still work, and a derive from the capability itself is {}",
            page.result(1),
            status_name(page.result(2))
        );
    }
    if page.result(3) != 0 || page.result(4) != Refusal::NoCapability as u64 {
        fail!(
            "with one less, which the kernel is to move, a's call was {}, and a derive from a's handle afterwards {}",
            status_name(page.result(3)),
            status_name(page.result(4))
        );
    }
    println!(
        "hostile: BS-82 row {row}: the move refused too-large, the capability and its {hangs} {what} as before; with one less the move is delivered and a's handle names nothing"
    );
    Ok(())
}
