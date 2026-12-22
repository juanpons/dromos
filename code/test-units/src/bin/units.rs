//! The test unit of area 1.1, "Units": BS-1 to BS-7 of specs/BEHAVIOUR-SPECS.md.
//!
//! Booted as the first unit it is `t`: it runs each scenario and writes one console line for
//! it, `BS-n: passed` or `BS-n: FAILED: <what was observed>`, then `units: done`.
//!
//! The units a scenario names are created from this same image. Such a unit learns what it is
//! to do from the memory object passed as its handle 0, a page it maps: the page holds its
//! role and parameters, and is where it counts and reports, since `t` maps the page too.
//!
//! There is no clock: `t` measures time as its own processor time (`read-unit` on itself),
//! which under any schedule is no longer than the time that passed.

#![no_std]
#![no_main]

use dromos_test_units::{
    NOT_DONE, Outcome, PAGE_RIGHTS, PENDING, Page, RIGHTS, ROLE_PAGE, SECOND, Seeded, T, TAKEN_PAGE, call_numbers,
    create, facts_of, fail, need, receive_numbers, reply_numbers, slot, status, status_name,
};
use unit::abi::{ITSELF, NO_HANDLE, Pass, Refusal, UnitFacts, first, right};
use unit::{create_endpoint, create_memory, derive, drop_capability, end, exit, map, println, read_unit, set_console, start_thread, unmap};

// ---- What a run can change -------------------------------------------------------------------

/// BS-4, BS-5: how long a count must stay unchanged after `end` returned. Fixed by the scenario.
const STILL_FOR: u64 = SECOND;
/// BS-2: how many calls are made among the units. Fixed by the scenario.
const CALLS: u64 = 1_000;
/// BS-2: the lists are read once every so many chains of calls.
const LISTS_EVERY: u64 = 50;
/// BS-7: how many seconds both threads spin, and the most a reading may be, in hundredths of
/// a percent. Fixed by the scenario.
const SPIN_SECONDS: u64 = 5;
const MOST_USE: u64 = 2_200;
const THREADS_SHARE: u64 = 20;

const QUOTA: u64 = 4 * 1024 * 1024;
const SHARE: u64 = 10;

mod role {
    /// Counts. Passed more than its page and the image, it first creates a unit like itself
    /// from the rest: handles 0 page, 1 image, 2 the next unit's page, 3… the pages below.
    pub const COUNT: u64 = 1;
    /// BS-3: tries every handle with every right, and calls handle 1 with what it found.
    pub const PROBE: u64 = 2;
    /// BS-6: creates an endpoint and a memory object, and passes them in a call on handle 1.
    pub const GIVER: u64 = 3;
    /// BS-6: receives the two on handle 1, and uses them when told to.
    pub const TAKER: u64 = 4;
    /// BS-2: receives on handle 1 and passes calls on to handles 2 and 3.
    pub const PEER: u64 = 5;
    /// BS-7: starts a second thread, which calls handle 1 once; both spin.
    pub const THREADS: u64 = 6;
}

#[unsafe(no_mangle)]
fn main(capabilities: u64) {
    // The first unit holds itself as `first::SELF` and has no creator; a created unit holds
    // its page, an image or an endpoint there, or nothing.
    let mut none = [0u64; 0];
    match read_unit(first::SELF, &mut none) {
        Ok(facts) if facts.creator == 0 => test(facts),
        _ => created(capabilities),
    }
}

// ---- The created units -----------------------------------------------------------------------

fn created(capabilities: u64) -> ! {
    let writable = map(0, ROLE_PAGE, right::READ | right::WRITE);
    let readable = if writable.is_err() { map(0, ROLE_PAGE, right::READ) } else { Ok(()) };
    if readable.is_err() {
        // Only BS-3's unit holds a page it cannot map.
        probe(capabilities, status(&writable), status(&readable));
    }
    let page = Page(ROLE_PAGE);
    match page.get(slot::ROLE) {
        role::COUNT => count(page, capabilities),
        role::PROBE => {
            // It should not have been mappable; the probe will report the right `map` too.
            let _ = unmap(0, ROLE_PAGE);
            probe(capabilities, status(&writable), status(&readable))
        }
        role::GIVER => giver(page),
        role::TAKER => taker(page),
        role::PEER => peer(page, capabilities),
        role::THREADS => threads(page),
        _ => exit(),
    }
}

fn spin(page: Page, slot: usize) -> ! {
    let mut n = 0u64;
    loop {
        n = n.wrapping_add(1);
        page.set(slot, n);
    }
}

/// Parameters: 0 the quota and 1 the share for the unit it creates.
fn count(page: Page, capabilities: u64) -> ! {
    if capabilities > 2 {
        let mut pass = [Pass { handle: 0, rights: 0 }; 8];
        pass[0] = Pass { handle: 2, rights: right::READ | right::WRITE | right::MAP };
        pass[1] = Pass { handle: 1, rights: right::READ };
        let mut used = 2;
        for handle in 3..capabilities.min(8) {
            pass[used] = Pass { handle, rights: right::READ | right::WRITE | right::MAP };
            used += 1;
        }
        let result = create(1, page.parameter(0), page.parameter(1), &pass[..used]);
        page.set_result(0, status(&result));
    }
    page.set(slot::STAGE, 1);
    spin(page, slot::COUNT)
}

/// BS-3. Reports in a call on handle 1, since it holds nothing it could write to:
/// 0 the status of mapping handle 0 writable, 1 read-only, 2 how many capabilities it was
/// started with, 3 how many handles accepted a right, 4 how many were not empty, 5 the rights
/// handle 0 accepted, 6 those handle 1 accepted, 7 the first other handle that was not empty,
/// 8 how many answers were neither accepted, `no-right` nor `no-capability`.
fn probe(capabilities: u64, writable: u64, readable: u64) -> ! {
    let mut report = [writable, readable, capabilities, 0, 0, 0, 0, PENDING, 0];
    for handle in 0..1024u64 {
        let mut accepted = 0u64;
        let mut held = false;
        for &rights in &RIGHTS {
            match derive(handle, rights) {
                Ok(derived) => {
                    accepted |= rights;
                    held = true;
                    // The derived capability took a slot: give it back before going on.
                    let _ = drop_capability(derived);
                }
                Err(Refusal::NoCapability) => {}
                Err(Refusal::NoRight) => held = true,
                Err(_) => {
                    held = true;
                    report[8] += 1;
                }
            }
        }
        if accepted != 0 {
            report[3] += 1;
        }
        if held {
            report[4] += 1;
            if handle > 1 && report[7] == PENDING {
                report[7] = handle;
            }
        }
        match handle {
            0 => report[5] = accepted,
            1 => report[6] = accepted,
            _ => {}
        }
    }
    let mut answer = [0u64; 1];
    let _ = call_numbers(1, &report, &[], &mut answer);
    exit()
}

/// BS-6's `a`, which holds itself as handle 2, to create with. Results: 0 create-endpoint,
/// 1 create-memory, 2 the call that passed them.
fn giver(page: Page) -> ! {
    let endpoint = create_endpoint(2);
    page.set_result(0, status(&endpoint));
    let memory = create_memory(2, 1);
    page.set_result(1, status(&memory));
    if let (Ok(endpoint), Ok(memory)) = (endpoint, memory) {
        let passed = [endpoint, memory];
        let mut answer = [0u64; 1];
        let result = call_numbers(1, &[], &passed, &mut answer);
        page.set_result(2, status(&result));
    }
    page.set(slot::STAGE, 1);
    spin(page, slot::COUNT)
}

/// BS-6's `b`. Results: 0 receive, 1 how many capabilities arrived, 2 the right `call` on the
/// endpoint and 3 the right `map` on the memory object before `a` ended, 4 the call on the
/// endpoint and 5 the map of the memory object after; then 6 and 7 its drop of each, and
/// 8 and 9 a second drop of each, which finds the slot empty.
fn taker(page: Page) -> ! {
    let mut taken = [NO_HANDLE; 2];
    let received = receive_numbers(1, &mut [], &mut taken);
    page.set_result(0, status(&received));
    if let Ok(received) = received {
        page.set_result(1, received.capability_count);
        let _ = reply_numbers(received.reply, &[]);
        for (n, rights) in [(0, right::CALL), (1, right::MAP)] {
            let derived = derive(taken[n], rights);
            page.set_result(2 + n, status(&derived));
            if let Ok(derived) = derived {
                let _ = drop_capability(derived);
            }
        }
    }
    page.set(slot::STAGE, 1);
    while page.get(slot::GO) == 0 {
        core::hint::spin_loop();
    }
    let mut answer = [0u64; 1];
    page.set_result(4, status(&call_numbers(taken[0], &[], &[], &mut answer)));
    page.set_result(5, status(&map(taken[1], TAKEN_PAGE, right::READ)));
    for n in 0..2 {
        page.set_result(6 + n, status(&drop_capability(taken[n])));
    }
    for n in 0..2 {
        page.set_result(8 + n, status(&drop_capability(taken[n])));
    }
    page.set(slot::STAGE, 2);
    exit()
}

/// BS-2's `a`, `b` and `c`, numbered 0, 1 and 2. Parameters: 0 which unit handle 2 calls,
/// 1 which handle 3 calls, 2 the quota and 3 the share for the unit it creates.
/// Handles: 0 page, 1 its endpoint to receive on, 2 and 3 the other two's to call; and when it
/// is to create a unit: 4 the image, 5 to 8 that unit's four.
/// Results: 0 create-unit, 1 the created unit's id as read through the handle returned,
/// 2 a receive that was refused.
///
/// A request is `[how many further units, the first of them, the second]`. The answer is
/// `[status, how many ids, ids…]`: the unit id in the request's stamp, and for a request
/// passed on, the id in the stamp of its reply and the ids that reply held.
fn peer(page: Page, capabilities: u64) -> ! {
    if capabilities > 4 {
        let pass = [
            Pass { handle: 5, rights: right::READ | right::WRITE | right::MAP },
            Pass { handle: 6, rights: right::RECEIVE },
            Pass { handle: 7, rights: right::CALL },
            Pass { handle: 8, rights: right::CALL },
        ];
        let result = create(4, page.parameter(2), page.parameter(3), &pass);
        page.set_result(0, status(&result));
        if let Ok(unit) = result {
            let mut none = [0u64; 0];
            if let Ok(facts) = read_unit(unit, &mut none) {
                page.set_result(1, facts.id);
            }
        }
    }
    page.set(slot::STAGE, 1);
    loop {
        let mut request = [0u64; 3];
        let received = match receive_numbers(1, &mut request, &mut []) {
            Ok(received) => received,
            Err(refusal) => {
                page.set_result(2, refusal as u64);
                exit()
            }
        };
        let mut answer = [0u64; 12];
        let mut ids = 0;
        answer[2] = received.stamp.unit;
        ids += 1;
        if request[0] > 0 {
            let handle = if request[1] == page.parameter(0) {
                2
            } else if request[1] == page.parameter(1) {
                3
            } else {
                NO_HANDLE
            };
            let onward = [request[0] - 1, request[2], PENDING];
            let mut back = [0u64; 8];
            if handle == NO_HANDLE {
                answer[0] = NOT_DONE;
            } else {
                match call_numbers(handle, &onward, &[], &mut back) {
                    Ok((length, stamp)) => {
                        answer[2 + ids] = stamp.unit;
                        ids += 1;
                        answer[0] = back[0];
                        let held = (back[1] as usize).min(length.saturating_sub(2)).min(6);
                        for n in 0..held {
                            answer[2 + ids] = back[2 + n];
                            ids += 1;
                        }
                    }
                    Err(refusal) => answer[0] = refusal as u64,
                }
            }
        }
        answer[1] = ids as u64;
        let _ = reply_numbers(received.reply, &answer[..2 + ids]);
    }
}

const THREAD_STACK: usize = 32 * 1024;

#[repr(C, align(16))]
struct Stack([u8; THREAD_STACK]);

static mut SECOND_STACK: Stack = Stack([0; THREAD_STACK]);

/// BS-7's `a`, which holds itself as handle 2, to start a thread with. Results:
/// 0 start-thread, 1 the second thread's call.
fn threads(page: Page) -> ! {
    let top = (&raw const SECOND_STACK) as u64 + THREAD_STACK as u64;
    let started = start_thread(2, second_thread, top);
    page.set_result(0, status(&started));
    page.set(slot::STAGE, 1);
    spin(page, slot::COUNT)
}

extern "C" fn second_thread() -> ! {
    // The unit's memory and capability table are this thread's too.
    let page = Page(ROLE_PAGE);
    let mut answer = [0u64; 1];
    let result = call_numbers(1, &[], &[], &mut answer);
    page.set_result(1, status(&result));
    spin(page, slot::COUNT_2)
}


/// Ends `a`, and watches the counts for `STILL_FOR` after the call returned.
fn end_and_watch(t: &T, a: u64, pages: &[(&str, Page)]) -> Outcome {
    if let Err(refusal) = end(a) {
        fail!("t's end of a was refused {}", refusal.name());
    }
    let mut at_return = [0u64; 4];
    for (n, (_, page)) in pages.iter().enumerate() {
        at_return[n] = page.get(slot::COUNT);
    }
    let mut moved = usize::MAX;
    let changed = t.wait(STILL_FOR, || {
        for (n, (_, page)) in pages.iter().enumerate() {
            if page.get(slot::COUNT) != at_return[n] {
                moved = n;
                return true;
            }
        }
        false
    })?;
    if changed {
        let (name, page) = pages[moved];
        fail!(
            "{name}'s count went from {} to {} after end returned",
            at_return[moved],
            page.get(slot::COUNT)
        );
    }
    Ok(())
}

fn test(own: UnitFacts) -> ! {
    set_console(first::CONSOLE);
    let mut t = T::new(own.id);
    // Those that wait in `receive`, and so cannot give up, come last: should a unit never
    // call, the lines of the others are written already.
    let scenarios: [(u64, fn(&mut T) -> Outcome); 7] =
        [(1, bs_1), (4, bs_4), (5, bs_5), (6, bs_6), (2, bs_2), (3, bs_3), (7, bs_7)];
    for (number, scenario) in scenarios {
        let outcome = scenario(&mut t);
        t.clean();
        match outcome {
            Ok(()) => println!("BS-{number}: passed"),
            Err(why) => println!("BS-{number}: FAILED: {why}"),
        }
    }
    println!("units: done");
    exit()
}

/// BS-1: the units `t` can read are those its handles name and those they list as created.
fn bs_1(t: &mut T) -> Outcome {
    let mut read = 0;
    for handle in 0..1024u64 {
        let mut created = [0u64; 8];
        let Ok(facts) = read_unit(handle, &mut created) else { continue };
        read += 1;
        if facts.id != t.id {
            fail!("handle {handle} reads a unit with id {}, and t's is {}", facts.id, t.id);
        }
        if facts.creator != 0 {
            fail!("t reads its creator as {}, not 0", facts.creator);
        }
        if facts.created != 0 {
            fail!("t's list holds {} created units, the first with id {}", facts.created, created[0]);
        }
    }
    if read != 1 {
        fail!("{read} of t's handles read a unit, not 1");
    }
    Ok(())
}

/// BS-4.
fn bs_4(t: &mut T) -> Outcome {
    let (memory, page) = t.page(role::COUNT)?;
    let a = t.unit("a", QUOTA, SHARE, &[Pass { handle: memory, rights: PAGE_RIGHTS }])?;
    let pages = [("a", page)];
    t.counting(&pages)?;
    end_and_watch(t, a, &pages)
}

/// BS-5.
fn bs_5(t: &mut T) -> Outcome {
    let (memory_a, page_a) = t.page(role::COUNT)?;
    let (memory_b, page_b) = t.page(role::COUNT)?;
    let (memory_c, page_c) = t.page(role::COUNT)?;
    // Each gives the next what it needs, and keeps a share of 10 and 4 MiB itself.
    page_a.set(slot::PARAMETER, 2 * QUOTA);
    page_a.set(slot::PARAMETER + 1, 2 * SHARE);
    page_b.set(slot::PARAMETER, QUOTA);
    page_b.set(slot::PARAMETER + 1, SHARE);
    let a = t.unit(
        "a",
        3 * QUOTA,
        3 * SHARE,
        &[
            Pass { handle: memory_a, rights: PAGE_RIGHTS },
            Pass { handle: first::IMAGE, rights: right::READ },
            Pass { handle: memory_b, rights: PAGE_RIGHTS },
            Pass { handle: memory_c, rights: PAGE_RIGHTS },
        ],
    )?;
    let pages = [("a", page_a), ("b", page_b), ("c", page_c)];
    let begun = t.started(&pages, 1);
    for (name, page, made) in [("a", page_a, "b"), ("b", page_b, "c")] {
        let result = page.result(0);
        if result != 0 && result != PENDING {
            fail!("{name}'s create-unit for {made} was refused {}", status_name(result));
        }
    }
    begun?;
    t.counting(&pages)?;
    end_and_watch(t, a, &pages)
}

/// BS-6. `b` is `t`'s, so that it outlives `a`; `a` passes the two capabilities in a call on
/// an endpoint of `t`'s that `b` receives on.
fn bs_6(t: &mut T) -> Outcome {
    let (memory_a, page_a) = t.page(role::GIVER)?;
    let (memory_b, page_b) = t.page(role::TAKER)?;
    let between = t.endpoint()?;
    t.unit(
        "b",
        QUOTA,
        SHARE,
        &[Pass { handle: memory_b, rights: PAGE_RIGHTS }, Pass { handle: between, rights: right::RECEIVE }],
    )?;
    let a = t.unit(
        "a",
        QUOTA,
        SHARE,
        &[
            Pass { handle: memory_a, rights: PAGE_RIGHTS },
            Pass { handle: between, rights: right::CALL },
            Pass { handle: ITSELF, rights: right::CREATE },
        ],
    )?;
    let begun = t.started(&[("a", page_a), ("b", page_b)], 1);
    for (n, what) in [(0, "create-endpoint"), (1, "create-memory"), (2, "call passing the two to b")] {
        let result = page_a.result(n);
        if result != 0 && result != PENDING {
            fail!("a's {what} was refused {}", status_name(result));
        }
    }
    begun?;
    if page_a.result(2) != 0 {
        fail!("a's call passing the two to b: {}", status_name(page_a.result(2)));
    }
    if page_b.result(0) != 0 || page_b.result(1) != 2 {
        fail!("b's receive: {}, with {} capabilities, not 2", status_name(page_b.result(0)), page_b.result(1));
    }
    if page_b.result(2) != 0 || page_b.result(3) != 0 {
        fail!(
            "before a ended, b's endpoint capability answered {} to call and its memory capability {} to map",
            status_name(page_b.result(2)),
            status_name(page_b.result(3))
        );
    }
    if let Err(refusal) = end(a) {
        fail!("t's end of a was refused {}", refusal.name());
    }
    page_b.set(slot::GO, 1);
    t.started(&[("b after a ended", page_b)], 2)?;
    let (called, mapped) = (page_b.result(4), page_b.result(5));
    let ended = Refusal::Ended as u64;
    if called != ended || mapped != ended {
        fail!(
            "after a ended, b's call on the endpoint: {}; b's map of the memory object: {}",
            status_name(called),
            status_name(mapped)
        );
    }
    if page_b.result(6) != 0 || page_b.result(7) != 0 {
        fail!(
            "after a ended, b's drop of the endpoint capability: {}; of the memory capability: {}",
            status_name(page_b.result(6)),
            status_name(page_b.result(7))
        );
    }
    // A drop that succeeded emptied the slot (FS-6): the handle names nothing now (FS-8).
    let empty = Refusal::NoCapability as u64;
    if page_b.result(8) != empty || page_b.result(9) != empty {
        fail!(
            "after b's drops succeeded, a second drop of the endpoint capability: {}; of the memory capability: {}",
            status_name(page_b.result(8)),
            status_name(page_b.result(9))
        );
    }
    Ok(())
}

/// BS-2. `t` makes each call of a chain's first: a chain names one, two or three of a, b and
/// c, in a seeded order, each calling the next. A unit answers with the ids it saw in stamps.
fn bs_2(t: &mut T) -> Outcome {
    let (memory_a, page_a) = t.page(role::PEER)?;
    let (memory_b, page_b) = t.page(role::PEER)?;
    let (memory_c, page_c) = t.page(role::PEER)?;
    let endpoints = [t.endpoint()?, t.endpoint()?, t.endpoint()?];
    // Which unit each one's handles 2 and 3 call.
    for (page, others) in [(page_a, [1, 2]), (page_b, [0, 2]), (page_c, [0, 1])] {
        page.set(slot::PARAMETER, others[0]);
        page.set(slot::PARAMETER + 1, others[1]);
    }
    page_a.set(slot::PARAMETER + 2, QUOTA);
    page_a.set(slot::PARAMETER + 3, SHARE);
    let a = t.unit(
        "a",
        2 * QUOTA,
        2 * SHARE,
        &[
            Pass { handle: memory_a, rights: PAGE_RIGHTS },
            Pass { handle: endpoints[0], rights: right::RECEIVE },
            Pass { handle: endpoints[1], rights: right::CALL },
            Pass { handle: endpoints[2], rights: right::CALL },
            Pass { handle: first::IMAGE, rights: right::READ },
            Pass { handle: memory_c, rights: PAGE_RIGHTS },
            Pass { handle: endpoints[2], rights: right::RECEIVE },
            Pass { handle: endpoints[0], rights: right::CALL },
            Pass { handle: endpoints[1], rights: right::CALL },
        ],
    )?;
    let b = t.unit(
        "b",
        QUOTA,
        SHARE,
        &[
            Pass { handle: memory_b, rights: PAGE_RIGHTS },
            Pass { handle: endpoints[1], rights: right::RECEIVE },
            Pass { handle: endpoints[0], rights: right::CALL },
            Pass { handle: endpoints[2], rights: right::CALL },
        ],
    )?;
    let begun = t.started(&[("a", page_a), ("b", page_b), ("c", page_c)], 1);
    if page_a.result(0) != 0 && page_a.result(0) != PENDING {
        fail!("a's create-unit for c was refused {}", status_name(page_a.result(0)));
    }
    begun?;

    // The ids `create-unit` answers for: read through the handles it returned, c's by a.
    let id_a = need!("t's read-unit on a", facts_of(a)).id;
    let id_b = need!("t's read-unit on b", facts_of(b)).id;
    let id_c = page_a.result(1);
    if id_c == PENDING {
        fail!("a could not read c through the handle create-unit returned");
    }
    let known = [t.id, id_a, id_b, id_c];
    for n in 0..4 {
        for m in 0..n {
            if known[n] == known[m] {
                fail!("two of t, a, b and c have the same id: {} {} {} {}", known[0], known[1], known[2], known[3]);
            }
        }
    }

    let seed = t.time()? | 1;
    println!("units: BS-2 seed {seed}");
    let mut seeded = Seeded(seed);
    let names = ["a", "b", "c"];
    let (mut calls, mut chains) = (0u64, 0u64);
    while calls < CALLS {
        let mut order = [0u64, 1, 2];
        for n in (1..3).rev() {
            order.swap(n, (seeded.next() % (n as u64 + 1)) as usize);
        }
        let length = 1 + seeded.next() % 3;
        let request = [length - 1, order[1], order[2]];
        let mut answer = [0u64; 12];
        let first_called = names[order[0] as usize];
        let (held, stamp) = match call_numbers(endpoints[order[0] as usize], &request, &[], &mut answer) {
            Ok(result) => result,
            Err(refusal) => fail!("call {calls}, t's on {first_called}, was refused {}", refusal.name()),
        };
        if !known.contains(&stamp.unit) {
            fail!("after {calls} calls, the stamp of {first_called}'s reply to t carries id {}; t, a, b, c are {} {} {} {}",
                stamp.unit, known[0], known[1], known[2], known[3]);
        }
        if held < 2 || answer[0] != 0 || answer[1] as usize != held - 2 {
            fail!("after {calls} calls, a chain of {length} from {first_called} answered {} with {} of {} numbers",
                status_name(answer[0]), held, answer[1].wrapping_add(2));
        }
        // One stamp for each call of the chain and one for each reply but the last, t's own.
        if answer[1] != 2 * length - 1 {
            fail!("after {calls} calls, a chain of {length} from {first_called} saw {} stamps, not {}",
                answer[1], 2 * length - 1);
        }
        for &id in &answer[2..held] {
            if !known.contains(&id) {
                fail!("after {calls} calls, a stamp in a chain of {length} from {first_called} carries id {id}; t, a, b, c are {} {} {} {}",
                    known[0], known[1], known[2], known[3]);
            }
        }
        calls += length;
        chains += 1;

        if chains % LISTS_EVERY == 1 {
            for (name, handle) in [("t", first::SELF), ("a", a), ("b", b)] {
                let mut list = [0u64; 8];
                let facts = match read_unit(handle, &mut list) {
                    Ok(facts) => facts,
                    Err(refusal) => fail!("after {calls} calls, read-unit on {name} was refused {}", refusal.name()),
                };
                let listed = (facts.created as usize).min(list.len());
                let seen = [facts.id, if name == "t" { t.id } else { facts.creator }];
                for &id in seen.iter().chain(&list[..listed]) {
                    if !known.contains(&id) {
                        fail!("after {calls} calls, {name}'s facts and list hold id {id}; t, a, b, c are {} {} {} {}",
                            known[0], known[1], known[2], known[3]);
                    }
                }
            }
        }
    }
    Ok(())
}

/// BS-3. `a` holds a memory capability it cannot map, so it reports in a call on the endpoint.
fn bs_3(t: &mut T) -> Outcome {
    let (memory, _page) = t.page(role::PROBE)?;
    let endpoint = t.endpoint()?;
    t.unit(
        "a",
        QUOTA,
        SHARE,
        &[Pass { handle: memory, rights: right::READ }, Pass { handle: endpoint, rights: right::CALL }],
    )?;
    let mut report = [PENDING; 9];
    let received = need!("t's receive of a's report", receive_numbers(endpoint, &mut report, &mut []));
    let _ = reply_numbers(received.reply, &[]);
    if received.length != 72 {
        fail!("a's report is {} bytes, not 72", received.length);
    }
    let [writable, readable, started_with, accepted, held, memory_rights, endpoint_rights, other, odd] = report;
    if started_with != 2 {
        fail!("a was started with {started_with} capabilities, not 2");
    }
    if accepted != 2 || held != 2 {
        if other != PENDING {
            fail!("{accepted} handles accepted a right and {held} were not empty; besides 0 and 1, handle {other}");
        }
        fail!("{accepted} handles accepted a right and {held} were not empty, of which handle 0 accepted rights {memory_rights:#x} and handle 1 {endpoint_rights:#x}");
    }
    if odd != 0 {
        fail!("{odd} answers to derive were neither accepted, no-right nor no-capability");
    }
    if memory_rights != right::READ {
        fail!("the memory capability accepted rights {memory_rights:#x}, not read ({:#x}) alone", right::READ);
    }
    if endpoint_rights != right::CALL {
        fail!("the endpoint capability accepted rights {endpoint_rights:#x}, not call ({:#x}) alone", right::CALL);
    }
    let no_right = Refusal::NoRight as u64;
    if writable != no_right || readable != no_right {
        fail!(
            "a's map of the memory capability: writable {}, read-only {}; both should be refused no-right",
            status_name(writable),
            status_name(readable)
        );
    }
    Ok(())
}

/// BS-7. A second is 1 s of the machine's time, which `t` has no clock for: spinning, `t`
/// runs for its own share of it, so it takes a second to have passed when its own processor
/// time has grown by that share of 1 s.
fn bs_7(t: &mut T) -> Outcome {
    let (memory, page) = t.page(role::THREADS)?;
    let endpoint = t.endpoint()?;
    let a = t.unit(
        "a",
        QUOTA,
        THREADS_SHARE,
        &[
            Pass { handle: memory, rights: PAGE_RIGHTS },
            Pass { handle: endpoint, rights: right::CALL },
            Pass { handle: ITSELF, rights: right::CREATE },
        ],
    )?;
    let begun = t.started(&[("a", page)], 1);
    if page.result(0) != 0 && page.result(0) != PENDING {
        fail!("a's start-thread was refused {}", status_name(page.result(0)));
    }
    begun?;
    let id_a = need!("t's read-unit on a", facts_of(a)).id;

    let received = need!("t's receive of the second thread's call", receive_numbers(endpoint, &mut [], &mut []));
    let stamped = received.stamp.unit;
    let _ = reply_numbers(received.reply, &[]);
    if stamped != id_a {
        fail!("the stamp t received carries unit id {stamped}, and a's is {id_a}");
    }

    let own = need!("t's read-unit on itself", facts_of(first::SELF));
    let share = if own.share == 0 || own.share > 100 { 100 } else { own.share };
    let counts = (page.get(slot::COUNT), page.get(slot::COUNT_2));
    let mut worst = (0u64, 0u64);
    for second in 1..=SPIN_SECONDS {
        let (time_before, used_before) = (t.time()?, need!("t's read-unit on a", facts_of(a)).used_nanoseconds);
        t.wait(SECOND / 100 * share, || false)?;
        let (time_after, used_after) = (t.time()?, need!("t's read-unit on a", facts_of(a)).used_nanoseconds);
        let passed = (time_after - time_before) / share * 100;
        let used = used_after.wrapping_sub(used_before);
        // In hundredths of a percent.
        let reading = used.saturating_mul(10_000) / passed.max(1);
        if reading > worst.0 {
            worst = (reading, second);
        }
    }
    if page.get(slot::COUNT) == counts.0 || page.get(slot::COUNT_2) == counts.1 {
        fail!(
            "in {SPIN_SECONDS} s the first thread's count went from {} to {} and the second's from {} to {}: both should spin",
            counts.0,
            page.get(slot::COUNT),
            counts.1,
            page.get(slot::COUNT_2)
        );
    }
    if worst.0 > MOST_USE {
        fail!(
            "a's use in second {} was {}.{:02} percent, above 22 (t's own share reads {})",
            worst.1,
            worst.0 / 100,
            worst.0 % 100,
            own.share
        );
    }
    Ok(())
}
