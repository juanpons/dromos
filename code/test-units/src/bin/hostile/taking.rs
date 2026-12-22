//! BS-57: a receiver takes no more than it asked for.
//!
//! `b` receives asking for at most 64 bytes and no capability. `a` calls with the row's
//! message, which is one byte or one capability too many, and then with 64 bytes and no
//! capability, which `b` takes: so `b`'s `receive` returns, and what it then holds can be
//! compared with what it held before. "As before" is: the words `b` named for the message
//! hold what they held; `b` still waits; its memory held, as `t` reads it, is the same; and
//! once the second call is answered its table has as many free slots.

use dromos_test_units::{
    Outcome, PAGE_RIGHTS, Page, ROLE_PAGE, T, buffer, fail, facts_of, message, need, slot, status, status_name,
};
use unit::abi::{Buffer, Call, NO_HANDLE, Pass, Receive, Refusal, Stamp, right};
use unit::{derive, println, receive, reply, revoke};

use crate::{QUOTA, idle, images, role, wait_go};

/// What the words `b` names hold before it receives.
const UNTOUCHED: u64 = 0x5E17_1E55_5E17_1E55;
/// What the 64 bytes that fit carry, in each word; and the 65 that do not.
const FITS: u64 = 0x0057_F175_0000;
const TOO_MANY: u64 = 0x0057_BAD0_0000;
/// The words of the page `b` names for the bytes: 8 it asks for, and 8 after them; then the
/// words it names for capabilities, of which it asks for none.
const BYTES_AT: usize = 256;
const CAPABILITIES_AT: usize = 280;

/// How many slots of the unit's capability table are free: it derives from handle 0 until it
/// is refused, and revokes what it derived.
fn free_slots() -> u64 {
    let mut free = 0;
    while derive(0, right::READ).is_ok() {
        free += 1;
    }
    let _ = revoke(0);
    free
}

/// BS-57's `b`. Handle 1: the endpoint, with `receive`. Results: 0 the free slots of its
/// table before it receives; 1 the status of the receive, 2 the length and 3 how many
/// capabilities it says came, 4 whether a reply handle came, 5 the reply's status, 6 the free
/// slots afterwards.
pub(crate) fn takes(page: Page) -> ! {
    // Once before, so that whatever the table grows by to be filled is there in both counts.
    free_slots();
    for n in 0..16 {
        page.set(BYTES_AT + n, UNTOUCHED);
    }
    for n in 0..8 {
        page.set(CAPABILITIES_AT + n, UNTOUCHED);
    }
    page.set_result(0, free_slots());
    page.set(slot::STAGE, 1);
    let mut arguments = Receive {
        buffer: Buffer {
            bytes: ROLE_PAGE + 8 * BYTES_AT as u64,
            most_bytes: 64,
            capabilities: ROLE_PAGE + 8 * CAPABILITIES_AT as u64,
            most_capabilities: 0,
        },
        length: UNTOUCHED,
        capability_count: UNTOUCHED,
        reply: NO_HANDLE,
        stamp: Stamp::empty(),
    };
    let received = receive(1, &mut arguments);
    page.set_result(1, status(&received));
    page.set_result(2, arguments.length);
    page.set_result(3, arguments.capability_count);
    page.set_result(4, (arguments.reply != NO_HANDLE) as u64);
    page.set_result(5, status(&reply(arguments.reply, &message(&[], &[]))));
    page.set_result(6, free_slots());
    page.set(slot::STAGE, 2);
    idle()
}

/// BS-57's `a`. Handle 1: the endpoint, with `call`; handle 2: a memory capability. Parameter
/// 0: the row. Told to go it calls with the row's message: result 0; told again, with what
/// fits: result 1. Result 2: whether its capability still derives after the first call.
pub(crate) fn sends(page: Page) -> ! {
    let mut sent = [0u64; 9];
    let call = |words: &[u64], length: u64, capabilities: &[u64]| {
        let mut arguments = Call {
            send: message(words, capabilities),
            reply: buffer(&mut [], &mut []),
            reply_length: 0,
            reply_capability_count: 0,
            stamp: Stamp::empty(),
        };
        arguments.send.length = length;
        status(&unit::call(1, &mut arguments))
    };
    page.set(slot::STAGE, 1);
    wait_go(page, 1);
    let first = if page.parameter(0) == 0 {
        sent.fill(TOO_MANY);
        call(&sent, 65, &[])
    } else {
        sent[0] = TOO_MANY;
        call(&sent, 8, &[2])
    };
    page.set_result(0, first);
    page.set_result(2, status(&derive(2, right::READ)));
    page.set(slot::STAGE, 2);
    wait_go(page, 2);
    sent.fill(FITS);
    page.set_result(1, call(&sent, 64, &[]));
    page.set(slot::STAGE, 3);
    idle()
}

pub(crate) fn bs_57(t: &mut T, row: u64) -> Outcome {
    let endpoint = t.endpoint()?;
    let (b_memory, b_page) = t.page(role::TAKES)?;
    let b = t.unit(
        "b",
        QUOTA,
        20,
        &[Pass { handle: b_memory, rights: PAGE_RIGHTS }, Pass { handle: endpoint, rights: right::RECEIVE }],
    )?;
    let (a_memory, a_page) = t.page(role::SENDS)?;
    a_page.set(slot::PARAMETER, row);
    let passed = images::object(t, 1)?;
    t.unit(
        "a",
        QUOTA,
        20,
        &[
            Pass { handle: a_memory, rights: PAGE_RIGHTS },
            Pass { handle: endpoint, rights: right::CALL },
            Pass { handle: passed, rights: right::READ | right::MAP },
        ],
    )?;
    t.started(&[("a", a_page), ("b", b_page)], 1)?;
    if !t.waiting(b, || false)? {
        fail!("b did not come to wait in its receive");
    }
    let before = need!("t's read-unit on b", facts_of(b));
    a_page.set(slot::GO, 1);
    t.started(&[("a", a_page)], 2)?;
    let too_large = Refusal::TooLarge as u64;
    if a_page.result(0) != too_large {
        fail!("a's call was {}, not refused too-large", status_name(a_page.result(0)));
    }
    if a_page.result(2) != 0 {
        fail!("after its refused call a's derive from the capability it named in it was {}", status_name(a_page.result(2)));
    }
    let after = need!("t's read-unit on b", facts_of(b));
    if after.waiting != 1 || b_page.get(slot::STAGE) != 1 {
        fail!("after a's refused call b no longer waits in its receive: {} of its threads wait, and its receive returned {}", after.waiting, status_name(b_page.result(1)));
    }
    if after.held != before.held {
        fail!("b held {} bytes of memory before a's refused call and {} after it", before.held, after.held);
    }
    let touched = |from: usize, words: usize| (0..words).find(|&n| b_page.get(from + n) != UNTOUCHED);
    if let Some(word) = touched(BYTES_AT, 16) {
        fail!("a's refused call wrote to the words b named for the bytes: word {word} holds {:#x}", b_page.get(BYTES_AT + word));
    }
    if let Some(word) = touched(CAPABILITIES_AT, 8) {
        fail!("a's refused call wrote to the words b named for capabilities: word {word} holds {:#x}", b_page.get(CAPABILITIES_AT + word));
    }
    // The call that fits.
    a_page.set(slot::GO, 2);
    t.started(&[("a", a_page)], 3)?;
    t.started(&[("b", b_page)], 2)?;
    let result = |n: usize| b_page.result(n);
    if a_page.result(1) != 0 || result(1) != 0 {
        fail!(
            "the call of 64 bytes and no capability, which fits: a's call was {} and b's receive {}",
            status_name(a_page.result(1)),
            status_name(result(1))
        );
    }
    if result(2) != 64 || result(3) != 0 || result(4) != 1 || result(5) != 0 {
        fail!(
            "b's receive returned {} bytes and {} capabilities, {} reply handle, and its reply was {}",
            result(2),
            result(3),
            if result(4) == 1 { "with a" } else { "without a" },
            status_name(result(5))
        );
    }
    if let Some(word) = (0..8).find(|&n| b_page.get(BYTES_AT + n) != FITS) {
        fail!("of the 64 bytes that fit, word {word} arrived as {:#x}, not {FITS:#x}", b_page.get(BYTES_AT + word));
    }
    if let Some(word) = touched(BYTES_AT + 8, 8).or(touched(CAPABILITIES_AT, 8)) {
        fail!("the call that fits wrote beyond the 64 bytes b asked for, or to the words it named for capabilities: word {word}");
    }
    if result(0) != result(6) {
        fail!("b's capability table had {} free slots before it received and {} after it replied", result(0), result(6));
    }
    let last = need!("t's read-unit on b", facts_of(b));
    if last.held != before.held {
        fail!("b held {} bytes of memory before the calls and {} after them", before.held, last.held);
    }
    println!(
        "hostile: BS-57 row {row}: a's call refused too-large; b waited on, its {} bytes of memory held and {} free slots unchanged, then took the 64 bytes",
        before.held,
        result(0)
    );
    Ok(())
}
