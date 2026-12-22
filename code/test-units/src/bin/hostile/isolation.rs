//! BS-51: a unit sees nothing of one it shares nothing with.
//!
//! `a` runs a script of 10,000 system calls and writes what each returned, its status and its
//! value, to a record `t` reads. `a` is made anew for each of the 100 runs, so each starts
//! from the same state; beside each runs a `b` made with another seed. The script is drawn
//! from one seed for all runs, and from what the calls before returned: the handles `a` was
//! given. The 100 records must be the same in every byte.
//!
//! `a`'s calls: `derive`, `drop`, `revoke`; `create-memory`, `map`, `unmap`,
//! `create-endpoint`; `stamp`; `read-unit` on itself and on what else it holds; `call` to a
//! unit of its own making, which answers; `create-unit` from an image and `end`; `yield`; and
//! calls with handles that name nothing, and numbers above the last.
//!
//! What the script does not ask for, or what is left out of the record:
//! - unit ids, which count up over all units (FS-39), `b`'s among them: in what `stamp` and
//!   `read-unit` write, the fields that hold an id are set to nothing before the record takes them;
//! - the processor time used, in what `read-unit` writes: time is not `a`'s alone (#10);
//! - how many of a unit's threads wait: the unit that answers `a` is between two receives or
//!   in one, as its own running falls.
//!
//! `a` and `b` are both made by `t`, and hold no capability for a common object: each has its
//! own page, its own image for the units it makes, and `a` alone this image and the record.
//!
//! `b` does what could disturb: it fills its capability table and empties it, fills its quota
//! with memory and gives it back, makes units and ends them, makes seeded system calls of
//! every number, and after as many rounds as its seed says, faults. `t` makes another `b`,
//! with the next seed, whenever it finds none running.

use core::ptr::{read_volatile, write_volatile};
use dromos_test_units::{
    Outcome, PAGE_RIGHTS, Page, SECOND, Seeded, T, Why, facts_of, fail, slot,
};
use unit::abi::{Call, ITSELF, Message, NO_HANDLE, PAGE, Pass, Stamp, call, first, right, state};
use unit::{create_endpoint, create_memory, drop_capability, end, println, raw, revoke, unmap, yield_now};

use crate::images::{self, YIELDS};
use crate::{KIB, MIB, Make, NOT_MAPPED, idle, make, role, seed_for};

/// How many calls the script has, and how many times it is run. Fixed by the scenario.
const CALLS: u64 = 10_000;
const RUNS: u64 = 100;
/// The record: two words for each call.
const RECORD_PAGES: u64 = CALLS * 16 / PAGE + 1;
const RECORD_AT: u64 = 0x5000_0000;
const CHILD_AT: u64 = 0x5800_0000;
const MAP_AT: u64 = 0x6800_0000;
const A_QUOTA: u64 = 16 * MIB;
const B_QUOTA: u64 = 16 * MIB;
const SMALL_QUOTA: u64 = 512 * KIB;

/// `a`'s handles.
mod held {
    pub const ITSELF: u64 = 1;
    pub const RECORD: u64 = 2;
    pub const SMALL: u64 = 3;
    pub const IMAGE: u64 = 4;
}

fn mix(hash: u64, value: u64) -> u64 {
    (hash ^ value).wrapping_mul(0x0000_0100_0000_01B3)
}

/// `a`. Parameter 0: the script's seed. Its stage is 1 when it is ready, 2 when the script is
/// done; 9 when it could not prepare, with why in result 0.
pub(crate) fn script(page: Page) -> ! {
    let stop = |why: u64| -> ! {
        page.set_result(0, why);
        page.set(slot::STAGE, 9);
        idle()
    };
    // Before the script: the record, an endpoint, and a unit that answers on it.
    if images::mapped(held::RECORD, RECORD_AT).is_err() {
        stop(1);
    }
    let Ok(endpoint) = create_endpoint(held::ITSELF) else { stop(2) };
    let Ok(memory) = create_memory(held::ITSELF, 1) else { stop(3) };
    if images::mapped(memory, CHILD_AT).is_err() {
        stop(4);
    }
    let child = Page(CHILD_AT);
    child.set(slot::ROLE, role::SERVES);
    let pass = [Pass { handle: memory, rights: PAGE_RIGHTS }, Pass { handle: endpoint, rights: right::RECEIVE }];
    let Ok(server) = make(&Make { image: held::IMAGE, ..Make::plain(4 * MIB, 5) }, &pass) else { stop(5) };
    while !matches!(facts_of(server), Ok(facts) if facts.waiting == 1) {
        yield_now();
    }
    page.set(slot::STAGE, 1);

    // What the script knows it holds: handles, and for each whether it is a memory object, a
    // unit it made, or something else. The first three are never dropped.
    const MOST: usize = 48;
    let mut handles = [NO_HANDLE; MOST];
    let mut kinds = [0u8; MOST];
    let (memory_kind, unit_kind) = (1u8, 2u8);
    handles[..3].copy_from_slice(&[held::ITSELF, held::SMALL, endpoint]);
    let mut count = 3usize;
    let mut lost = [0xDEAD_0000u64; 8];
    let mut seeded = Seeded(page.parameter(0));
    let mut calls = 0u64;
    let record = |n: u64, number: u64, returned: (u64, u64)| {
        // SAFETY: the record is mapped at `RECORD_AT`, to write, and holds two words a call.
        unsafe {
            write_volatile((RECORD_AT + n * 16) as *mut u64, number << 32 | returned.0);
            write_volatile((RECORD_AT + n * 16 + 8) as *mut u64, returned.1);
        }
    };
    while calls < CALLS {
        let draw = seeded.next();
        let pick = (draw >> 16) as usize % count;
        let any = handles[pick];
        let made = |calls: &mut u64, number: u64, a: u64, b: u64, c: u64| {
            let returned = raw(number, a, b, c, 0, 0, 0);
            record(*calls, number, returned);
            *calls += 1;
            returned
        };
        match draw % 80 {
            0..20 if count < MOST => {
                let (status, value) = made(&mut calls, call::DERIVE, any, (draw >> 32) & 127 & (draw >> 40), 0);
                if status == 0 {
                    handles[count] = value;
                    kinds[count] = kinds[pick];
                    count += 1;
                }
            }
            0..32 if pick >= 3 => {
                made(&mut calls, call::DROP, any, 0, 0);
                lost[calls as usize % 8] = any;
                count -= 1;
                handles[pick] = handles[count];
                kinds[pick] = kinds[count];
            }
            // Not the endpoint: the unit that answers receives through a derivation of it.
            32..36 if pick != 2 => {
                made(&mut calls, call::REVOKE, any, 0, 0);
            }
            36..42 if count < MOST => {
                let (status, value) = made(&mut calls, call::CREATE_MEMORY, held::ITSELF, 1 + (draw >> 32) % 8, 0);
                if status == 0 {
                    handles[count] = value;
                    kinds[count] = memory_kind;
                    count += 1;
                }
            }
            42..46 => {
                let (status, _) = made(&mut calls, call::MAP, any, MAP_AT, if draw >> 32 & 1 == 0 { 1 } else { 3 });
                if status == 0 && calls < CALLS {
                    made(&mut calls, call::UNMAP, any, MAP_AT, 0);
                }
            }
            46..49 if count < MOST => {
                let (status, value) = made(&mut calls, call::CREATE_ENDPOINT, held::ITSELF, 0, 0);
                if status == 0 {
                    handles[count] = value;
                    count += 1;
                }
            }
            49..53 => {
                // Its own stamp: the record takes it without the unit's id.
                let mut stamp = Stamp::empty();
                let returned = raw(call::STAMP, &raw mut stamp as u64, 0, 0, 0, 0, 0);
                let mut hash = mix(mix(returned.1, stamp.lineage_length), stamp.labels);
                for byte in stamp.lineage {
                    hash = mix(hash, byte as u64);
                }
                record(calls, call::STAMP, (returned.0, hash));
                calls += 1;
            }
            53..59 => {
                // What `read-unit` writes, without the ids, the time used, and the threads waiting.
                let mut facts = [0u64; 10];
                let of = if draw % 80 < 57 { held::ITSELF } else { any };
                let returned = raw(call::READ_UNIT, of, facts.as_mut_ptr() as u64, 80, 0, 0, 0);
                let mut hash = returned.1;
                for (n, value) in facts.into_iter().enumerate() {
                    if ![0, 1, 5, 8].contains(&n) {
                        hash = mix(hash, value);
                    }
                }
                record(calls, call::READ_UNIT, (returned.0, hash));
                calls += 1;
            }
            59..63 => {
                // A call to the unit that answers: the record takes the reply's length and number.
                let sent = [calls, draw];
                let mut answer = [0u64; 2];
                let mut arguments = Call {
                    send: Message { bytes: sent.as_ptr() as u64, length: 16, capabilities: 0, capability_count: 0 },
                    reply: dromos_test_units::buffer(&mut answer, &mut []),
                    reply_length: 0,
                    reply_capability_count: 0,
                    stamp: Stamp::empty(),
                };
                let returned = raw(call::CALL, endpoint, &raw mut arguments as u64, 0, 0, 0, 0);
                let hash = mix(mix(mix(returned.1, arguments.reply_length), arguments.reply_capability_count), answer[0]);
                record(calls, call::CALL, (returned.0, hash));
                calls += 1;
            }
            63 if count < MOST => {
                let pass = [Pass { handle: any, rights: (draw >> 32) & 127 }];
                let made = make(&Make { image: held::SMALL, ..Make::plain(SMALL_QUOTA, 0) }, &pass[..(draw >> 40 & 1) as usize]);
                record(calls, call::CREATE_UNIT, (dromos_test_units::status(&made), made.unwrap_or(0)));
                calls += 1;
                if let Ok(unit) = made {
                    handles[count] = unit;
                    kinds[count] = unit_kind;
                    count += 1;
                }
            }
            64..66 => {
                // A unit it made, if it holds one; else whatever was drawn.
                let unit = (0..count).find(|&n| kinds[n] == unit_kind).map(|n| handles[n]).unwrap_or(any);
                if unit != held::ITSELF {
                    made(&mut calls, call::END, unit, 0, 0);
                }
            }
            66..70 => {
                made(&mut calls, call::YIELD, 0, 0, 0);
            }
            70..74 => {
                made(&mut calls, 21 + (draw >> 32) % 40, any, draw >> 40, 0);
            }
            74..77 => {
                made(&mut calls, [call::DERIVE, call::MAP, call::READ_UNIT][(draw >> 32) as usize % 3], lost[(draw >> 40) as usize % 8], 1, 0);
            }
            _ => {
                made(&mut calls, call::DERIVE, any, 0, 0);
            }
        }
    }
    page.set(slot::COUNT, calls);
    page.set(slot::STAGE, 2);
    let _ = memory_kind;
    idle()
}

/// `b`. Handles: 1 itself, 2 an image of its own. Parameter 0: its seed. It counts its rounds.
pub(crate) fn disturbs(page: Page) -> ! {
    let mut seeded = Seeded(page.parameter(0));
    let faults_after = 2 + seeded.next() % 24;
    let mut rounds = 0u64;
    loop {
        match seeded.next() % 4 {
            0 => {
                // The capability table, filled and emptied.
                while unit::derive(0, right::READ).is_ok() {}
                let _ = revoke(0);
            }
            1 => {
                // The quota, filled with memory and given back.
                let mut objects = [NO_HANDLE; 80];
                let mut made = 0;
                while made < objects.len() {
                    match create_memory(1, 64) {
                        Ok(handle) => objects[made] = handle,
                        Err(_) => break,
                    }
                    made += 1;
                }
                if made > 0 && images::mapped(objects[0], MAP_AT).is_ok() {
                    // SAFETY: the object is mapped here, to write.
                    unsafe { write_volatile(MAP_AT as *mut u64, rounds) };
                    let _ = unmap(objects[0], MAP_AT);
                }
                for &handle in &objects[..made] {
                    let _ = drop_capability(handle);
                }
            }
            2 => {
                // Units, made and ended.
                let mut units = [NO_HANDLE; 8];
                for unit in units.iter_mut() {
                    *unit = make(&Make { image: 2, ..Make::plain(SMALL_QUOTA, 0) }, &[]).unwrap_or(NO_HANDLE);
                }
                for unit in units {
                    let _ = end(unit);
                    let _ = drop_capability(unit);
                }
            }
            _ => {
                // System calls of every number but those that end it or leave it waiting.
                for _ in 0..200 {
                    let number = seeded.next() % 28;
                    let argument = |draw: u64| match draw % 4 {
                        0 => draw >> 8 & 3,
                        1 => draw >> 8,
                        2 => NOT_MAPPED,
                        _ => crate::UPPER_START | draw,
                    };
                    if ![call::EXIT, call::CALL, call::RECEIVE, call::TEST_SEAM].contains(&number) {
                        raw(number, argument(seeded.next()), argument(seeded.next()), argument(seeded.next()), 0, 0, 0);
                    }
                }
            }
        }
        rounds += 1;
        page.set(slot::COUNT, rounds);
        if rounds >= faults_after {
            // SAFETY: none is claimed: it is to fault.
            unsafe {
                match seeded.next() % 3 {
                    0 => {
                        read_volatile(NOT_MAPPED as *const u8);
                    }
                    1 => core::arch::asm!("hlt"),
                    _ => core::arch::asm!("div {zero}", zero = in(reg) 0u64, inout("rax") 1u64 => _, inout("rdx") 0u64 => _),
                }
            }
        }
    }
}

pub(crate) fn bs_51(t: &mut T) -> Outcome {
    let seed = seed_for(t, 51)?;
    let script_seed = Seeded(seed).full() | 1;
    let (record, record_at) = t.memory(RECORD_PAGES)?;
    let (_, reference_at) = t.memory(RECORD_PAGES)?;
    let words = 2 * CALLS;
    let word = |base: u64, n: u64| {
        // SAFETY: `t` maps both objects, each of `RECORD_PAGES`, and `n` is below `words`.
        unsafe { read_volatile((base + n * 8) as *const u64) }
    };
    let images_of = [images::image(t, 4 * PAGE, &YIELDS)?, images::image(t, 4 * PAGE, &YIELDS)?];
    let (a_memory, a_page) = t.page(role::SCRIPT)?;
    let (b_memory, b_page) = t.page(role::DISTURBS)?;
    let mut b = NO_HANDLE;
    let (mut b_made, mut b_rounds, mut b_faulted, mut b_least) = (0u64, 0u64, 0u64, u64::MAX);
    let mut hash = 0u64;
    let mut outcome = Ok(());
    'runs: for run in 0..RUNS {
        for n in 0..words {
            // SAFETY: as in `word`; `t` maps the record to write.
            unsafe { write_volatile((record_at + n * 8) as *mut u64, 0) }
        }
        // Another `b`, with the run's own seed.
        let mut another = |b: &mut u64, counted: &mut u64| -> Result<(), Why> {
            if *b != NO_HANDLE {
                *counted += b_page.get(slot::COUNT);
                let _ = end(*b);
                let _ = drop_capability(*b);
            }
            b_made += 1;
            b_page.set(slot::PARAMETER, Seeded(seed ^ b_made.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1).full() | 1);
            b_page.set(slot::COUNT, 0);
            *b = match make(
                &Make::plain(B_QUOTA, 30),
                &[
                    Pass { handle: b_memory, rights: PAGE_RIGHTS },
                    Pass { handle: ITSELF, rights: right::READ | right::CREATE },
                    Pass { handle: images_of[1].handle, rights: right::READ },
                ],
            ) {
                Ok(unit) => unit,
                Err(refusal) => fail!("create-unit for b was refused {}", refusal.name()),
            };
            Ok(())
        };
        let before = b_rounds;
        another(&mut b, &mut b_rounds)?;
        a_page.set(slot::PARAMETER, script_seed);
        a_page.set(slot::STAGE, 0);
        a_page.set(slot::COUNT, 0);
        let a = match make(
            &Make::plain(A_QUOTA, 30),
            &[
                Pass { handle: a_memory, rights: PAGE_RIGHTS },
                Pass { handle: ITSELF, rights: right::READ | right::CREATE },
                Pass { handle: record, rights: PAGE_RIGHTS },
                Pass { handle: images_of[0].handle, rights: right::READ },
                Pass { handle: first::IMAGE, rights: right::READ },
            ],
        ) {
            Ok(unit) => unit,
            Err(refusal) => fail!("create-unit for a, in run {run}, was refused {}", refusal.name()),
        };
        // While `a` runs, `b` is made anew whenever it has faulted.
        let mut began = t.time()?;
        let done = loop {
            let stage = a_page.get(slot::STAGE);
            if stage >= 2 {
                break stage == 2;
            }
            if !matches!(facts_of(b), Ok(facts) if facts.state == state::RUNNING) {
                b_faulted += 1;
                another(&mut b, &mut b_rounds)?;
            }
            if t.time()? - began > 20 * SECOND || crate::state_name(a) != "running" {
                began = u64::MAX;
                break false;
            }
            yield_now();
        };
        let beside = b_rounds + b_page.get(slot::COUNT) - before;
        b_least = b_least.min(beside);
        let state = crate::state_name(a);
        let _ = end(a);
        let _ = drop_capability(a);
        if !done {
            outcome = Err(Why::new(format_args!(
                "in run {run} a did not finish its script: {}; t reads it as {}, at stage {}, its step of preparing {}",
                if began == u64::MAX { "not in 20 s of t's running, or it stopped" } else { "it could not prepare" },
                state,
                a_page.get(slot::STAGE),
                a_page.result(0)
            )));
            break 'runs;
        }
        if a_page.get(slot::COUNT) != CALLS {
            outcome = Err(Why::new(format_args!("in run {run} a made {} calls, not {CALLS}", a_page.get(slot::COUNT))));
            break 'runs;
        }
        if run == 0 {
            for n in 0..words {
                let value = word(record_at, n);
                hash = mix(hash, value);
                // SAFETY: `t` maps the second object to write.
                unsafe { write_volatile((reference_at + n * 8) as *mut u64, value) }
            }
            continue;
        }
        if let Some(n) = (0..words).find(|&n| word(record_at, n) != word(reference_at, n)) {
            let call = n / 2;
            outcome = Err(Why::new(format_args!(
                "a's record of run {run} differs from that of run 0 at call {call} (script seed {script_seed}): the system call {} returned the status {} and the value {:#x} in run 0, and {} with {:#x} in run {run}",
                word(reference_at, 2 * call) >> 32,
                word(reference_at, 2 * call) & 0xFFFF_FFFF,
                word(reference_at, 2 * call + 1),
                word(record_at, 2 * call) & 0xFFFF_FFFF,
                word(record_at, 2 * call + 1),
            )));
            break 'runs;
        }
    }
    if b != NO_HANDLE {
        let _ = end(b);
        let _ = drop_capability(b);
    }
    // How the statuses of the script fell, from the first run's record.
    let mut statuses = [0u64; 8];
    for call in 0..CALLS {
        statuses[(word(reference_at, 2 * call) & 7) as usize] += 1;
    }
    println!(
        "hostile: BS-51 script seed {script_seed}: {CALLS} calls, of which {} accepted, no-capability {}, no-right {}, over-quota {}, too-large {}, ended {}, not-cleared {}, bad-argument {}; the record's hash {hash:016x}",
        statuses[0], statuses[1], statuses[2], statuses[3], statuses[4], statuses[5], statuses[6], statuses[7]
    );
    println!("hostile: BS-51 {b_made} units b beside {RUNS} runs of a, {b_faulted} made after one had faulted; the fewest rounds of b beside one run of a: {b_least}");
    outcome?;
    if b_least == 0 {
        fail!("in one run of a, b made no round beside it");
    }
    Ok(())
}
