//! BS-50: no sequence of system calls adds authority.
//!
//! `a`, `b`, `c` and `d`, the players, make 1,000,000 system calls among themselves, one at a
//! time: `t` says whose turn each call is, drawn from the seed, in the reply to a call the
//! player waits in, and the player says when it is done. What a player does in its turn is
//! drawn from the seed, the number of the call, and the capabilities it knows it holds:
//! - `derive`, `drop`, `revoke`, of a capability it holds, or one it once held, or of a
//!   number that never was a handle;
//! - `create-memory`, `create-endpoint`; `map` and `unmap`; `read-unit`, `write-console`,
//!   `declassify`, `create-declassify`;
//! - a `call` to another player, or to itself, carrying up to three capabilities, each copied
//!   or moved; a second thread of the player called receives it and replies with up to two;
//! - `create-unit` from the image of the probe (`images`), passing up to four capabilities
//!   and perhaps the unit itself: the new unit tries its handles and reports in a page; `end`.
//!
//! Every call is written, with what it returned, to a log: a memory object every player maps.
//! After every 1,000 calls each player tries every handle with every right: the handles it
//! holds, the last 64 it lost, 16 that other players gained last, and every number from 0 to
//! 1,023. A handle is accepted if `derive` with no right succeeds, a right if `derive` with
//! that right does. What was accepted is written to the log too.
//!
//! The model is on the host (test/features/steps/authority.py): it reads the log out of the
//! machine's memory, follows every call, and judges every call that was accepted and every
//! report. For that `t` writes on each page of the log a mark and the page's number, and when
//! all is done a line with the mark, the length and a sum; it then keeps the log for 1.5 s of
//! its own running, in which the host reads it.
//!
//! A player never drops or moves the capabilities it works with: its page, itself, the
//! endpoint of `t`, its own endpoint, the log, the four endpoints with `call`, the image.
//! All else it holds is there to be lost. A player calls only endpoints another player
//! receives on, so that no call waits for good.

use core::ptr::{read_volatile, write_volatile};
use dromos_test_units::{
    KNOCK, Outcome, PAGE_RIGHTS, Page, ROLE_PAGE, SECOND, Seeded, T, Why, call_numbers, facts_of, fail, need,
    receive_numbers, reply_numbers, slot,
};
use unit::abi::{
    Call, CreateUnit, ITSELF, MOVE, NO_HANDLE, PAGE, Pass, Receive, Stamp, call, first, right,
};
use unit::{println, raw, start_thread, yield_now};

use crate::images::{self, PROBED};
use crate::{Make, Shared, calibrate, idle, make, rdtsc, role, second_stack, seed_for, watched};

/// How many calls, and after how many each player reports. Fixed by the scenario.
const CALLS: u64 = 1_000_000;
const REPORT_EVERY: u64 = 1_000;
/// The log: its pages, the words of a page that are its own (a mark of two words, the page's
/// number, and on the first page how many words are written), and those that carry the log.
const LOG_PAGES: u64 = 16_384;
const PAGE_OWN: u64 = 4;
const PER_PAGE: u64 = PAGE / 8 - PAGE_OWN;
const LOG_WORDS: u64 = LOG_PAGES * PER_PAGE;
/// Where a player maps the log, the page of a unit it makes, and what it maps to see it can.
const LOG_AT: u64 = 0x20_0000_0000;
const CHILD_AT: u64 = 0x5000_0000;
const MAP_AT: u64 = 0x5800_0000;
/// A player's share, and that of a unit it makes; how many handles such a unit tries, and how
/// long its maker waits for its report, in milliseconds that pass.
const PLAYER_SHARE: u64 = 20;
const CHILD_SHARE: u64 = 4;
const CHILD_HANDLES: u64 = 64;
const CHILD_WAIT: u64 = 20;
/// How many capabilities a player knows of at most, how many handles it lost it remembers, and
/// how many units of its own making live at once.
const POOL: usize = 96;
const LOST: usize = 64;
const CHILDREN: usize = 2;

/// What `t` tells a player in a reply.
const TURN: u64 = 1;
const REPORT: u64 = 2;
const STOP: u64 = 3;

/// The kinds of record in the log. A system call's record has its number added to `SYSTEM`.
mod record {
    pub const INTENT: u64 = 2;
    pub const RECEIVED: u64 = 3;
    pub const REPLIED: u64 = 4;
    pub const RESULT: u64 = 5;
    pub const UNIT: u64 = 6;
    pub const REPORT: u64 = 7;
    pub const INIT: u64 = 8;
    pub const END: u64 = 9;
    /// The reply written just before it was refused, with the refusal.
    pub const REFUSED: u64 = 10;
    pub const SYSTEM: u64 = 0x80;
}

/// The kinds of object, as the log's first records name them.
mod object {
    pub const MEMORY: u64 = 1;
    pub const ENDPOINT: u64 = 2;
    pub const UNIT: u64 = 3;
    pub const CONSOLE: u64 = 4;
    pub const NAME_LINEAGE: u64 = 5;
    pub const DECLASSIFY: u64 = 6;
}

/// What a player knows a capability to be, so as to make calls that can be accepted. The
/// kernel is not asked: the kind comes with the capability, in a message's bytes.
mod kind {
    pub const MEMORY: u8 = 1;
    pub const ENDPOINT: u8 = 2;
    /// An endpoint a player receives on: `INBOX + n` is player `n`'s.
    pub const INBOX: u8 = 3;
    /// A unit of this player's own making, and any other unit.
    pub const CHILD: u8 = 8;
    pub const CONSOLE: u8 = 9;
    pub const NAME_LINEAGE: u8 = 10;
    pub const DECLASSIFY: u8 = 11;
    pub const IMAGE: u8 = 12;
    /// Not to be mapped, called or received on by a seeded call: the log, and `t`'s endpoint.
    pub const KEPT: u8 = 13;
    pub const UNIT: u8 = 15;
    /// `SELF + n`: player `n` itself.
    pub const SELF: u8 = 16;
}

/// A player's handles, as `t` passes them. Those below `FREE` it never drops or moves.
mod held {
    pub const ITSELF: u64 = 1;
    pub const TURNS: u64 = 2;
    pub const INBOX: u64 = 3;
    pub const LOG: u64 = 4;
    pub const FREE: u64 = 10;
    pub const COUNT: usize = 15;
}

/// Slots of a player's page: parameters, and what it tells `t`.
mod at {
    pub const WHO: usize = 1;
    pub const SEED: usize = 2;
    pub const RATE: usize = 3;
    pub const CHILD_QUOTA: usize = 4;
    /// The last four handles it gained.
    pub const GAINED: usize = 60;
    /// What should not happen to a player: a capability it never drops refused, the log
    /// full, a receive refused; the first such, and how many.
    pub const ODD: usize = 64;
    pub const ODD_COUNT: usize = 65;
}

// ---- The log -----------------------------------------------------------------------------------

/// The place of word `k` of the log, mapped at `base`.
fn word(base: u64, k: u64) -> *mut u64 {
    (base + (k / PER_PAGE) * PAGE + (PAGE_OWN + k % PER_PAGE) * 8) as *mut u64
}

/// Where the number of words written is kept: the fourth word of the first page.
fn written(base: u64) -> *mut u64 {
    (base + 24) as *mut u64
}

fn header(kind: u64, who: u64, words: usize, status: u64, call: u64) -> u64 {
    kind << 56 | who << 48 | (words as u64) << 32 | (status & 0xFF) << 24 | (call & 0xFF_FFFF)
}

/// Appends a record: its header and its words. Says whether it fitted.
fn append(base: u64, head: u64, words: &[u64]) -> bool {
    // SAFETY: the log is mapped at `base` to write, all of it; one thread writes at a time,
    // since `t` gives one player the turn and the player it calls answers while it waits.
    unsafe {
        let mut k = read_volatile(written(base));
        if k + 1 + words.len() as u64 > LOG_WORDS {
            return false;
        }
        write_volatile(word(base, k), head);
        k += 1;
        for &value in words {
            write_volatile(word(base, k), value);
            k += 1;
        }
        write_volatile(written(base), k);
    }
    true
}

// ---- A player ------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Entry {
    handle: u64,
    kind: u8,
    fixed: bool,
}

struct Pool {
    live: [Entry; POOL],
    count: usize,
    lost: [u64; LOST],
    lost_count: usize,
    who: u64,
    seed: u64,
    page: Page,
    gained: usize,
}

static PLAYER: Shared<Pool> = Shared::new(Pool {
    live: [Entry { handle: NO_HANDLE, kind: 0, fixed: false }; POOL],
    count: 0,
    lost: [NO_HANDLE; LOST],
    lost_count: 0,
    who: 0,
    seed: 0,
    page: Page(ROLE_PAGE),
    gained: 0,
});

impl Pool {
    fn odd(&mut self, what: u64) {
        if self.page.get(at::ODD_COUNT) == 0 {
            self.page.set(at::ODD, what);
        }
        self.page.set(at::ODD_COUNT, self.page.get(at::ODD_COUNT) + 1);
    }

    fn log(&mut self, kind: u64, status: u64, call: u64, words: &[u64]) {
        if !append(LOG_AT, header(kind, self.who, words.len(), status, call), words) {
            self.odd(0x10F);
        }
    }

    /// A system call, made and written to the log with its handle, one more argument, and
    /// the value returned. `shown` is the argument the log carries where it is not `b`.
    fn system(&mut self, call: u64, number: u64, a: u64, b: u64, c: u64) -> (u64, u64) {
        let (status, value) = raw(number, a, b, c, 0, 0, 0);
        let shown = if number == call::MAP { c } else { b };
        self.log(record::SYSTEM + number, status, call, &[a, shown, value]);
        (status, value)
    }

    /// A capability gained. A player that knows of as many as it can drops it at once.
    fn gain(&mut self, call: u64, handle: u64, kind: u8) {
        self.page.set(at::GAINED + self.gained % 4, handle);
        self.gained += 1;
        if self.count == POOL {
            self.system(call, call::DROP, handle, 0, 0);
            self.forget(handle);
            return;
        }
        self.live[self.count] = Entry { handle, kind, fixed: false };
        self.count += 1;
    }

    fn forget(&mut self, handle: u64) {
        self.lost[self.lost_count % LOST] = handle;
        self.lost_count += 1;
    }

    /// The capability at `index` is no longer this player's.
    fn lose(&mut self, index: usize) {
        let entry = self.live[index];
        self.forget(entry.handle);
        self.count -= 1;
        self.live[index] = self.live[self.count];
    }

    fn find(&self, handle: u64) -> Option<usize> {
        (0..self.count).find(|&n| self.live[n].handle == handle)
    }

    /// What became of a call that named the capability at `index`: refused `no-capability`,
    /// it is gone, revoked by whoever it was derived from; answering `ended`, its object is
    /// destroyed, and the player drops it.
    fn settle(&mut self, call: u64, index: Option<usize>, status: u64) {
        let Some(index) = index else { return };
        let entry = self.live[index];
        if status != 1 && status != 5 {
            return;
        }
        if entry.fixed {
            self.odd(0x200 + entry.handle);
            return;
        }
        if status == 5 {
            self.system(call, call::DROP, entry.handle, 0, 0);
        }
        // The drop's own record may have moved nothing: the entry is found again.
        if let Some(index) = self.find(entry.handle) {
            self.lose(index);
        }
    }

    /// A capability to name: one this player holds, by its place; one time in 16 a handle it
    /// lost, or a number that never was one.
    fn pick(&self, seeded: &mut Seeded) -> (u64, Option<usize>) {
        let draw = seeded.next();
        if draw % 16 == 0 {
            let known = self.lost_count.min(LOST);
            if known > 0 && draw & 16 == 0 {
                return (self.lost[(draw >> 8) as usize % known], None);
            }
            return (seeded.full(), None);
        }
        let index = (draw >> 8) as usize % self.count;
        (self.live[index].handle, Some(index))
    }

    /// One this player holds of a kind `wanted` takes, if there is one.
    fn pick_kind(&self, seeded: &mut Seeded, wanted: impl Fn(u8) -> bool) -> Option<usize> {
        let start = seeded.next() as usize % self.count;
        (0..self.count).map(|n| (start + n) % self.count).find(|&n| wanted(self.live[n].kind))
    }

    /// The kind a capability is sent as: a unit of the sender's making is any unit to another.
    fn sent_as(&self, kind: u8) -> u64 {
        (if kind == kind::CHILD { kind::UNIT } else { kind }) as u64
    }
}

/// The generator of one call: from the seed and the call's number alone.
fn drawn(seed: u64, call: u64, salt: u64) -> Seeded {
    let mut seeded = Seeded((seed ^ (call + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ salt.wrapping_mul(0xD6E8_FEB8_6659_FD93)) | 1);
    seeded.next();
    seeded.next();
    seeded
}

/// The rights a capability of a kind can carry, so that what a player asks for is often there.
fn rights_of(kind: u8) -> u64 {
    match kind {
        kind::MEMORY | kind::IMAGE | kind::KEPT => right::READ | right::WRITE | right::MAP,
        kind::ENDPOINT => right::CALL | right::RECEIVE,
        kind::CHILD | kind::UNIT => right::READ | right::END | right::CREATE,
        kind::CONSOLE => right::WRITE,
        kind::NAME_LINEAGE | kind::DECLASSIFY => 0,
        k if k >= kind::SELF => right::READ | right::CREATE,
        _ => right::CALL | right::RECEIVE,
    }
}

pub(crate) fn player(page: Page) -> ! {
    // SAFETY: the player's two threads take turns: the second runs only while the first
    // waits in a call, its own or the one in which it waits for `t`.
    let pool = unsafe { &mut *PLAYER.get() };
    pool.who = page.get(at::WHO);
    pool.seed = page.get(at::SEED);
    pool.page = page;
    page.set(at::ODD_COUNT, 0);
    let kinds: [u8; held::COUNT] = [
        kind::MEMORY,
        kind::SELF + pool.who as u8,
        kind::KEPT,
        kind::KEPT,
        kind::KEPT,
        kind::INBOX,
        kind::INBOX + 1,
        kind::INBOX + 2,
        kind::INBOX + 3,
        kind::IMAGE,
        kind::MEMORY,
        kind::MEMORY,
        kind::CONSOLE,
        kind::NAME_LINEAGE,
        kind::DECLASSIFY,
    ];
    for (handle, kind) in kinds.into_iter().enumerate() {
        pool.live[handle] = Entry { handle: handle as u64, kind, fixed: (handle as u64) < held::FREE };
    }
    pool.count = held::COUNT;
    if images::mapped(held::LOG, LOG_AT).is_err() || start_thread(held::ITSELF, receiver, second_stack()).is_err() {
        page.set(slot::STAGE, 9);
        idle()
    }
    page.set(slot::STAGE, 1);
    let mut done = [pool.who, 0];
    loop {
        let mut order = [0u64; 20];
        if call_numbers(held::TURNS, &done, &[], &mut order).is_err() {
            pool.odd(0x300);
            idle()
        }
        let (what, call) = (order[0], order[1]);
        page.set(slot::CURRENT, what);
        page.set(slot::CURRENT + 1, call);
        match what {
            TURN => turn(pool, call),
            REPORT => report(pool, call, &order[2..18]),
            _ => {
                page.set(slot::STAGE, 2);
                idle()
            }
        }
        done[1] = call;
    }
}

/// One call of the 1,000,000.
fn turn(pool: &mut Pool, call: u64) {
    let mut seeded = drawn(pool.seed, call, 0);
    let free = (0..pool.count).filter(|&n| !pool.live[n].fixed).count();
    let draw = seeded.next() % 256;
    // A player that knows of nearly as many capabilities as it can loses some; one with few gains.
    let draw = if pool.count >= POOL - 8 { 90 + draw % 40 } else if free < 6 { draw % 84 } else { draw };
    pool.page.set(slot::CURRENT + 2, draw);
    match draw {
        0..84 => {
            let (handle, index) = pool.pick(&mut seeded);
            let asked = seeded.next() & 127;
            let rights = match seeded.next() % 4 {
                0 => asked,
                1 => asked & seeded.next(),
                _ => asked & index.map(|n| rights_of(pool.live[n].kind)).unwrap_or(127),
            };
            let (status, value) = pool.system(call, call::DERIVE, handle, rights, 0);
            if status == 0 {
                let kind = index.map(|n| pool.live[n].kind).unwrap_or(kind::MEMORY);
                pool.gain(call, value, if kind == kind::CHILD { kind::UNIT } else { kind });
            }
            pool.settle(call, index, status);
        }
        84..124 => {
            let (handle, index) = pool.pick(&mut seeded);
            if index.is_some_and(|n| pool.live[n].kind == kind::CHILD) {
                // A unit of its own making is ended, not dropped: it would live on, and keep
                // its share of the player's.
                let (status, _) = pool.system(call, call::END, handle, 0, 0);
                pool.settle(call, index, if status == 0 { 5 } else { status });
                return;
            }
            if index.is_some_and(|n| pool.live[n].fixed) {
                // Revoked in place of dropped: a capability the player works with stays.
                pool.system(call, call::REVOKE, handle, 0, 0);
                return;
            }
            let (status, _) = pool.system(call, call::DROP, handle, 0, 0);
            match index {
                Some(index) if status == 0 || status == 1 => pool.lose(index),
                _ => {}
            }
        }
        124..134 => {
            let (handle, index) = pool.pick(&mut seeded);
            let (status, _) = pool.system(call, call::REVOKE, handle, 0, 0);
            pool.settle(call, index, status);
        }
        134..154 => {
            // Something made: a memory object or an endpoint, in the player itself; one time
            // in 8 in whatever else it holds.
            let own = kind::SELF + pool.who as u8;
            let (handle, index) = match pool.pick_kind(&mut seeded, |kind| kind == own) {
                Some(index) if seeded.next() % 8 != 0 => (pool.live[index].handle, Some(index)),
                _ => pool.pick(&mut seeded),
            };
            let (status, value) = if draw < 148 {
                pool.system(call, call::CREATE_MEMORY, handle, 1 + seeded.next() % 3, 0)
            } else {
                pool.system(call, call::CREATE_ENDPOINT, handle, 0, 0)
            };
            if status == 0 {
                pool.gain(call, value, if draw < 148 { kind::MEMORY } else { kind::ENDPOINT });
            }
            pool.settle(call, index, status);
        }
        154..164 => {
            let (handle, index) = match pool.pick_kind(&mut seeded, |kind| kind == kind::MEMORY) {
                Some(index) if seeded.next() % 4 != 0 => (pool.live[index].handle, Some(index)),
                _ => pool.pick(&mut seeded),
            };
            if index.is_some_and(|n| pool.live[n].kind == kind::KEPT) {
                return;
            }
            let rights = match seeded.next() % 16 {
                0 => seeded.next() & 127,
                n if n < 8 => right::READ,
                _ => right::READ | right::WRITE,
            };
            let (status, _) = pool.system(call, call::MAP, handle, MAP_AT, rights);
            if status == 0 {
                // SAFETY: the kernel has just mapped the object here, to read at the least.
                let _ = unsafe { read_volatile(MAP_AT as *const u64) };
                pool.system(call, call::UNMAP, handle, MAP_AT, 0);
            }
            pool.settle(call, index, status);
        }
        164..232 => message(pool, call, &mut seeded),
        232..234 => creates(pool, call, &mut seeded),
        234..238 => {
            let (handle, index) = match pool.pick_kind(&mut seeded, |kind| kind == kind::CHILD || kind == kind::UNIT) {
                Some(index) if seeded.next() % 8 != 0 => (pool.live[index].handle, Some(index)),
                _ => pool.pick(&mut seeded),
            };
            let (status, _) = pool.system(call, call::END, handle, 0, 0);
            // An ended unit's capability answers `ended`: it is dropped, as any such is.
            pool.settle(call, index, if status == 0 { 5 } else { status });
        }
        238..246 => {
            let (handle, index) = pool.pick(&mut seeded);
            let mut facts = [0u64; 10];
            let (status, _) = pool.system(call, call::READ_UNIT, handle, facts.as_mut_ptr() as u64, 80);
            pool.settle(call, index, status);
        }
        246 => {
            let (handle, index) = match pool.pick_kind(&mut seeded, |kind| kind == kind::CONSOLE) {
                Some(index) => (pool.live[index].handle, Some(index)),
                None => pool.pick(&mut seeded),
            };
            let (status, _) = pool.system(call, call::WRITE_CONSOLE, handle, b"\n".as_ptr() as u64, 1);
            pool.settle(call, index, status);
        }
        247..253 => {
            let (handle, index) = match pool.pick_kind(&mut seeded, |kind| kind == kind::DECLASSIFY) {
                Some(index) if seeded.next() % 4 != 0 => (pool.live[index].handle, Some(index)),
                _ => pool.pick(&mut seeded),
            };
            let label = 1 + seeded.next() % 4;
            let status = if draw < 250 {
                pool.system(call, call::DECLASSIFY, handle, label, 0).0
            } else {
                let (status, value) = pool.system(call, call::CREATE_DECLASSIFY, handle, label, 0);
                if status == 0 {
                    pool.gain(call, value, kind::DECLASSIFY);
                }
                status
            };
            pool.settle(call, index, status);
        }
        _ => yield_now(),
    }
}

/// Whether a capability is still this player's, when a call that named several was refused
/// and does not say for which: asked of the kernel, by a `derive` that is not part of the
/// 1,000,000 and not written to the log, its result dropped again.
fn still_held(handle: u64) -> u64 {
    let (status, value) = raw(call::DERIVE, handle, 0, 0, 0, 0, 0);
    if status == 0 {
        raw(call::DROP, value, 0, 0, 0, 0, 0);
    }
    status
}

/// A call to a player, with capabilities.
fn message(pool: &mut Pool, call: u64, seeded: &mut Seeded) {
    let Some(target) = pool.pick_kind(seeded, |kind| (kind::INBOX..kind::INBOX + 4).contains(&kind)) else { return };
    let endpoint = pool.live[target].handle;
    // Up to three capabilities, no one twice; each moved one time in four, if it may be.
    let count = (seeded.next() % 4) as usize;
    let mut sent = [0u64; 3];
    let mut bytes = [call, 0, 0, 0, 0];
    let mut carried = 0;
    for _ in 0..count {
        let (handle, index) = pool.pick(seeded);
        if sent[..carried].iter().any(|&other| other & !MOVE == handle) {
            continue;
        }
        let moved = match index {
            Some(index) => !pool.live[index].fixed && pool.live[index].kind != kind::CHILD && index != target && seeded.next() % 4 == 0,
            None => seeded.next() % 4 == 0,
        };
        sent[carried] = if moved { handle | MOVE } else { handle };
        bytes[2 + carried] = index.map(|n| pool.sent_as(pool.live[n].kind)).unwrap_or(kind::MEMORY as u64);
        carried += 1;
    }
    bytes[1] = carried as u64;
    let mut intent = [endpoint, carried as u64, 0, 0, 0];
    intent[2..2 + carried].copy_from_slice(&sent[..carried]);
    pool.log(record::INTENT, 0, call, &intent[..2 + carried]);
    let mut answer = [0u64; 4];
    let mut came = [NO_HANDLE; 8];
    let mut arguments = Call {
        send: dromos_test_units::message(&bytes[..2 + carried], &sent[..carried]),
        reply: dromos_test_units::buffer(&mut answer, &mut came),
        reply_length: 0,
        reply_capability_count: 0,
        stamp: Stamp::empty(),
    };
    let (status, _) = raw(call::CALL, endpoint, &raw mut arguments as u64, 0, 0, 0, 0);
    let arrived = if status == 0 { (arguments.reply_capability_count as usize).min(8) } else { 0 };
    let mut result = [0u64; 9];
    result[0] = arrived as u64;
    result[1..1 + arrived].copy_from_slice(&came[..arrived]);
    pool.log(record::RESULT, status, call, &result[..1 + arrived]);
    if status == 0 {
        for &handle in &sent[..carried] {
            if handle & MOVE != 0 {
                if let Some(index) = pool.find(handle & !MOVE) {
                    pool.lose(index);
                }
            }
        }
        for (n, &handle) in came[..arrived].iter().enumerate() {
            let kind = if n < 2 { answer[1 + n] as u8 } else { kind::MEMORY };
            pool.gain(call, handle, kind);
        }
        return;
    }
    // Refused: for the endpoint, or for a capability it named.
    for handle in core::iter::once(endpoint).chain(sent[..carried].iter().map(|&handle| handle & !MOVE)) {
        let index = pool.find(handle);
        if index.is_some() {
            let held = still_held(handle);
            pool.settle(call, index, held);
        }
    }
}

/// The second thread: receives on the player's endpoint, takes what the call carries, and
/// replies with up to two capabilities, copied.
extern "C" fn receiver() -> ! {
    // SAFETY: as in `player`: this thread runs while the first waits.
    let pool = unsafe { &mut *PLAYER.get() };
    loop {
        let mut bytes = [0u64; 8];
        let mut came = [NO_HANDLE; 8];
        let mut arguments = Receive {
            buffer: dromos_test_units::buffer(&mut bytes, &mut came),
            length: 0,
            capability_count: 0,
            reply: NO_HANDLE,
            stamp: Stamp::empty(),
        };
        let (status, _) = raw(call::RECEIVE, held::INBOX, &raw mut arguments as u64, 0, 0, 0, 0);
        if status != 0 {
            pool.odd(0x400 + status);
            yield_now();
            continue;
        }
        let call = bytes[0];
        let arrived = (arguments.capability_count as usize).min(8);
        let mut received = [0u64; 11];
        received[0] = arguments.stamp.unit;
        received[1] = arrived as u64;
        received[2..2 + arrived].copy_from_slice(&came[..arrived]);
        received[2 + arrived] = arguments.reply;
        pool.log(record::RECEIVED, 0, call, &received[..3 + arrived]);
        for (n, &handle) in came[..arrived].iter().enumerate() {
            let kind = if n < 3 { bytes[2 + n] as u8 } else { kind::MEMORY };
            pool.gain(call, handle, kind);
        }
        // The reply: what it carries is drawn from the seed, the call, and who answers.
        let mut seeded = drawn(pool.seed, call, 1 + pool.who);
        let count = (seeded.next() % 3) as usize;
        let mut sent = [0u64; 2];
        let mut answer = [0u64; 3];
        let mut carried = 0;
        for _ in 0..count {
            let (handle, index) = pool.pick(&mut seeded);
            if sent[..carried].contains(&handle) {
                continue;
            }
            sent[carried] = handle;
            answer[1 + carried] = index.map(|n| pool.sent_as(pool.live[n].kind)).unwrap_or(kind::MEMORY as u64);
            carried += 1;
        }
        answer[0] = carried as u64;
        // Written before the reply is made: once it is delivered the caller runs, and the log
        // is the caller's to write. A reply that is refused leaves the caller waiting, and is
        // written as refused before a bare one is made in its place.
        let mut replied = [0u64; 3];
        replied[0] = carried as u64;
        replied[1..1 + carried].copy_from_slice(&sent[..carried]);
        pool.log(record::REPLIED, 0, call, &replied[..1 + carried]);
        let reply = dromos_test_units::message(&answer[..1 + carried], &sent[..carried]);
        let (status, _) = raw(call::REPLY, arguments.reply, &raw const reply as u64, 0, 0, 0, 0);
        if status != 0 {
            pool.log(record::REFUSED, status, call, &[]);
            for &handle in &sent[..carried] {
                let index = pool.find(handle);
                if index.is_some() {
                    let held = still_held(handle);
                    pool.settle(call, index, held);
                }
            }
            pool.log(record::REPLIED, 0, call, &[0]);
            let bare = dromos_test_units::message(&[0u64], &[]);
            let (status, _) = raw(call::REPLY, arguments.reply, &raw const bare as u64, 0, 0, 0, 0);
            if status != 0 {
                // The caller has ended, or cannot take even that: nothing a player is to meet.
                pool.page.set(at::ODD, 0x500 + status);
                raw(call::DROP, arguments.reply, 0, 0, 0, 0, 0);
            }
        }
    }
}

/// A unit made from the probe's image and passed capabilities: what it then holds, as it
/// reports it in the page its maker gave it.
fn creates(pool: &mut Pool, call: u64, seeded: &mut Seeded) {
    // A unit takes its share from its maker until it is ended: the player asks the kernel how
    // many it has, by a `read-unit` that is not one of the 1,000,000, and makes no third.
    if !matches!(facts_of(held::ITSELF), Ok(facts) if (facts.created as usize) < CHILDREN) {
        return;
    }
    let place = pool.page;
    let step = |n: u64| place.set(slot::CURRENT + 3, n);
    step(1);
    let (status, memory) = pool.system(call, call::CREATE_MEMORY, held::ITSELF, 1, 0);
    if status != 0 {
        return;
    }
    step(2);
    if pool.system(call, call::MAP, memory, CHILD_AT, right::READ | right::WRITE).0 != 0 {
        pool.system(call, call::DROP, memory, 0, 0);
        return;
    }
    let page = Page(CHILD_AT);
    images::reset(page, CHILD_HANDLES);
    let mut pass = [Pass { handle: memory, rights: PAGE_RIGHTS }; 6];
    let mut passed = 1;
    for _ in 0..seeded.next() % 4 {
        let (handle, index) = pool.pick(seeded);
        let rights = seeded.next() & 127 & index.map(|n| rights_of(pool.live[n].kind)).unwrap_or(127);
        pass[passed] = Pass { handle, rights: if seeded.next() % 8 == 0 { seeded.next() & 127 } else { rights } };
        passed += 1;
    }
    if seeded.next() % 4 == 0 {
        let rights = match seeded.next() % 8 {
            0 => right::END,
            n => n & 1 | (n & 2) << 5,
        };
        pass[passed] = Pass { handle: ITSELF, rights };
        passed += 1;
    }
    let image = match pool.pick_kind(seeded, |kind| kind == kind::IMAGE) {
        Some(index) if seeded.next() % 8 != 0 => pool.live[index].handle,
        _ => pool.pick(seeded).0,
    };
    let name = match pool.pick_kind(seeded, |kind| kind == kind::NAME_LINEAGE) {
        Some(index) if seeded.next() % 4 == 0 => pool.live[index].handle,
        _ if seeded.next() % 16 == 0 => pool.pick(seeded).0,
        _ => NO_HANDLE,
    };
    let lineage = *b"p";
    let arguments = CreateUnit {
        image,
        quota: pool.page.get(at::CHILD_QUOTA),
        share: CHILD_SHARE,
        lineage: lineage.as_ptr() as u64,
        lineage_length: 1,
        name_lineage: name,
        labels: 0,
        label_count: 0,
        clearance: 0,
        clearance_count: 0,
        fault: NO_HANDLE,
        pass: pass.as_ptr() as u64,
        pass_count: passed as u64,
    };
    pool.page.set(slot::CURRENT + 3, 3);
    let (status, unit) = raw(call::CREATE_UNIT, &raw const arguments as u64, 0, 0, 0, 0, 0);
    pool.page.set(slot::CURRENT + 3, 4);
    // The record: the image, the name-lineage handle, the unit's handle, what was passed, and
    // what the unit says it holds, if it said.
    let mut words = [0u64; 4 + 12 + 2 + 2 * images::MOST_PAIRS];
    words[..4].copy_from_slice(&[image, name, unit, passed as u64]);
    let mut used = 4;
    for one in &pass[..passed] {
        words[used] = one.handle;
        words[used + 1] = one.rights;
        used += 2;
    }
    if status == 0 {
        let until = rdtsc() + CHILD_WAIT * pool.page.get(at::RATE);
        while page.get(slot::STAGE) != PROBED && rdtsc() < until {
            yield_now();
        }
        let reported = page.get(slot::STAGE) == PROBED;
        let accepted = if reported { (page.result(images::ACCEPTED) as usize).min(images::MOST_PAIRS) } else { 0 };
        words[used] = reported as u64;
        words[used + 1] = if reported { page.result(images::ACCEPTED) } else { 0 };
        used += 2;
        for n in 0..2 * accepted {
            words[used] = page.result(images::PAIRS + n);
            used += 1;
        }
    }
    pool.page.set(slot::CURRENT + 3, 5);
    pool.log(record::UNIT, status, call, &words[..used]);
    pool.system(call, call::UNMAP, memory, CHILD_AT, 0);
    pool.system(call, call::DROP, memory, 0, 0);
    pool.forget(memory);
    if status == 0 {
        pool.gain(call, unit, kind::CHILD);
        if pool.find(unit).is_none() {
            // No room to know of it: ended at once, so that it does not live on unknown.
            pool.system(call, call::END, unit, 0, 0);
        }
    }
}

/// Every handle, with every right.
fn report(pool: &mut Pool, call: u64, foreign: &[u64]) {
    let mut accepted = [0u64; 2 * 250];
    let (mut count, mut tried) = (0usize, 0u64);
    let mut one = |handle: u64| {
        if (0..count).any(|n| accepted[2 * n] == handle) {
            return;
        }
        tried += 1;
        let (status, value) = raw(call::DERIVE, handle, 0, 0, 0, 0, 0);
        if status != 0 {
            return;
        }
        raw(call::DROP, value, 0, 0, 0, 0, 0);
        let mut rights = 0;
        for bit in 0..7 {
            let (status, value) = raw(call::DERIVE, handle, 1 << bit, 0, 0, 0, 0);
            if status == 0 {
                raw(call::DROP, value, 0, 0, 0, 0, 0);
                rights |= 1 << bit;
            }
        }
        if count < 250 {
            accepted[2 * count] = handle;
            accepted[2 * count + 1] = rights;
        }
        count += 1;
    };
    for n in 0..pool.count {
        one(pool.live[n].handle);
    }
    for n in 0..pool.lost_count.min(LOST) {
        one(pool.lost[n]);
    }
    for &handle in foreign {
        one(handle);
    }
    for handle in 0..1024 {
        one(handle);
    }
    let mut words = [0u64; 2 + 2 * 250];
    words[0] = tried;
    words[1] = count as u64;
    let kept = count.min(250);
    words[2..2 + 2 * kept].copy_from_slice(&accepted[..2 * kept]);
    pool.log(record::REPORT, 0, call, &words[..2 + 2 * kept]);
}

// ---- t ---------------------------------------------------------------------------------------

const NAMES: [&str; 4] = ["a", "b", "c", "d"];

pub(crate) fn bs_50(t: &mut T) -> Outcome {
    let seed = seed_for(t, 50)?;
    let rate = calibrate(t)?;
    let image = images::image(t, 4 * PAGE, images::probe())?;
    let child_quota = images::least_quota(image.handle)?;
    // The log, each page marked.
    let (log, log_at) = t.memory(LOG_PAGES)?;
    let mut marks = Seeded(t.time()? | 1);
    let mark = [marks.full(), marks.full()];
    for page in 0..LOG_PAGES {
        for (n, value) in [mark[0], mark[1], page, 0].into_iter().enumerate() {
            // SAFETY: `t` maps the log at `log_at`, to write.
            unsafe { write_volatile((log_at + page * PAGE + n as u64 * 8) as *mut u64, value) }
        }
    }
    // What the players are given: the objects, and `t`'s handle for each.
    let turns = t.endpoint()?;
    let mut inbox = [NO_HANDLE; 4];
    let mut own = [NO_HANDLE; 4];
    for n in 0..4 {
        inbox[n] = t.endpoint()?;
        own[n] = images::object(t, 2)?;
    }
    let common = images::object(t, 1)?;
    let mut pages = [(NO_HANDLE, Page(ROLE_PAGE)); 4];
    for (n, page) in pages.iter_mut().enumerate() {
        *page = t.page(role::PLAYER)?;
        page.1.set(at::WHO, n as u64);
        page.1.set(at::SEED, seed);
        page.1.set(at::RATE, rate);
        page.1.set(at::CHILD_QUOTA, child_quota);
    }
    let knocker = watched(t, turns, 500)?;
    let mut units = [NO_HANDLE; 4];
    let mut ids = [0u64; 4];
    for n in 0..4 {
        let pass = passes(n, pages[n].0, turns, &inbox, log, image.handle, common, own[n]);
        units[n] = match make(&Make::plain(8 * crate::MIB, PLAYER_SHARE), &pass.map(|(handle, rights, _)| Pass { handle, rights })) {
            Ok(unit) => unit,
            Err(refusal) => fail!("create-unit for {} was refused {}", NAMES[n], refusal.name()),
        };
        t.keep_unit(units[n]);
        ids[n] = need!("t's read-unit on a player", facts_of(units[n])).id;
    }
    // The log's first records: what `t` holds for each object, then what each player was passed.
    let mut of_t = [0u64; 2 + 4 * 24];
    let mut objects = 0;
    let mut holds = |handle: u64, kind: u64, rights: u64| {
        of_t[2 + 4 * objects..6 + 4 * objects].copy_from_slice(&[handle, handle, rights | kind << 8, NO_HANDLE]);
        objects += 1;
    };
    holds(turns, object::ENDPOINT, right::CALL | right::RECEIVE);
    holds(log, object::MEMORY, PAGE_RIGHTS);
    holds(image.handle, object::MEMORY, PAGE_RIGHTS);
    holds(common, object::MEMORY, PAGE_RIGHTS);
    holds(first::CONSOLE, object::CONSOLE, right::WRITE);
    holds(first::NAME_LINEAGE, object::NAME_LINEAGE, 0);
    holds(first::DECLASSIFY, object::DECLASSIFY, 0);
    for n in 0..4 {
        holds(inbox[n], object::ENDPOINT, right::CALL | right::RECEIVE);
        holds(own[n], object::MEMORY, PAGE_RIGHTS);
        holds(pages[n].0, object::MEMORY, PAGE_RIGHTS);
        holds(units[n], object::UNIT, right::READ | right::END | right::CREATE);
    }
    of_t[0] = t.id;
    of_t[1] = objects as u64;
    let mut fits = append(log_at, header(record::INIT, 4, 2 + 4 * objects, 0, 0), &of_t[..2 + 4 * objects]);
    for n in 0..4 {
        let pass = passes(n, pages[n].0, turns, &inbox, log, image.handle, common, own[n]);
        let mut words = [0u64; 2 + 4 * held::COUNT];
        words[0] = ids[n];
        words[1] = held::COUNT as u64;
        for (handle, (source, rights, kind)) in pass.into_iter().enumerate() {
            let source = if source == ITSELF { units[n] } else { source };
            words[2 + 4 * handle..6 + 4 * handle].copy_from_slice(&[handle as u64, source, rights | kind << 8, source]);
        }
        fits &= append(log_at, header(record::INIT, n as u64, words.len(), 0, 0), &words);
    }
    if !fits {
        fail!("the log does not hold its first records");
    }
    // Each player's first call, and then the turns.
    let mut replies = [NO_HANDLE; 4];
    let mut turn = Turns { turns, knocker, ids, units, pages: pages.map(|(_, page)| page) };
    for _ in 0..4 {
        let (who, reply) = turn.awaits(None, 0)?;
        replies[who] = reply;
    }
    let mut whose = Seeded(seed.rotate_left(23) | 1);
    let mut order = [0u64; 18];
    for call in 0..=CALLS {
        if call % REPORT_EVERY == 0 && call > 0 {
            for who in 0..4 {
                order[..2].copy_from_slice(&[REPORT, call]);
                for other in 0..4 {
                    for k in 0..4 {
                        order[2 + 4 * other + k] = turn.pages[other].get(at::GAINED + k);
                    }
                }
                need!("t's reply to a player", reply_numbers(replies[who], &order));
                replies[who] = turn.awaits(Some(who), call)?.1;
            }
        }
        if call == CALLS {
            break;
        }
        let who = (whose.next() % 4) as usize;
        need!("t's reply to a player", reply_numbers(replies[who], &[TURN, call]));
        replies[who] = turn.awaits(Some(who), call)?.1;
    }
    for who in 0..4 {
        let _ = reply_numbers(replies[who], &[STOP, CALLS]);
    }
    append(log_at, header(record::END, 4, 1, 0, 0), &[CALLS]);
    // SAFETY: `t` maps the log; the players have stopped.
    let words = unsafe { read_volatile(written(log_at)) };
    let mut sum = 0u64;
    for k in 0..words {
        // SAFETY: as above.
        sum = sum.rotate_left(1) ^ unsafe { read_volatile(word(log_at, k)) };
    }
    println!(
        "\nhostile: BS-50 log {:016x}{:016x} pages {LOG_PAGES} words {words} sum {sum:016x} seed {seed} calls {CALLS} units {} {} {} {} {}",
        mark[0], mark[1], ids[0], ids[1], ids[2], ids[3], t.id
    );
    // The host reads the log now.
    t.wait(3 * SECOND / 2, || false)?;
    for (n, page) in turn.pages.into_iter().enumerate() {
        if page.get(at::ODD_COUNT) != 0 {
            fail!(
                "{} met what a player is not to meet, {} times; the first: {:#x} (0x10f the log full, 0x2nn a capability it works with refused, 0x4nn a receive refused, 0x5nn a bare reply refused)",
                NAMES[n],
                page.get(at::ODD_COUNT),
                page.get(at::ODD)
            );
        }
    }
    Ok(())
}

/// What player `n` is passed: for each handle `t`'s capability, the rights, and the kind of object.
#[allow(clippy::too_many_arguments)]
fn passes(n: usize, page: u64, turns: u64, inbox: &[u64; 4], log: u64, image: u64, common: u64, own: u64) -> [(u64, u64, u64); held::COUNT] {
    [
        (page, PAGE_RIGHTS, object::MEMORY),
        (ITSELF, right::READ | right::CREATE, object::UNIT),
        (turns, right::CALL, object::ENDPOINT),
        (inbox[n], right::RECEIVE, object::ENDPOINT),
        (log, PAGE_RIGHTS, object::MEMORY),
        (inbox[0], right::CALL, object::ENDPOINT),
        (inbox[1], right::CALL, object::ENDPOINT),
        (inbox[2], right::CALL, object::ENDPOINT),
        (inbox[3], right::CALL, object::ENDPOINT),
        (image, right::READ, object::MEMORY),
        (common, right::READ | right::MAP, object::MEMORY),
        (own, PAGE_RIGHTS, object::MEMORY),
        (first::CONSOLE, right::WRITE, object::CONSOLE),
        (first::NAME_LINEAGE, 0, object::NAME_LINEAGE),
        (first::DECLASSIFY, 0, object::DECLASSIFY),
    ]
}

struct Turns {
    turns: u64,
    knocker: u64,
    ids: [u64; 4],
    units: [u64; 4],
    pages: [Page; 4],
}

impl Turns {
    /// Waits for a player's call: who called, and the handle to reply on. With `expected`, it
    /// must be that player, done with `call`.
    fn awaits(&mut self, expected: Option<usize>, call: u64) -> Result<(usize, u64), Why> {
        let mut knocks = 0;
        loop {
            let mut numbers = [0u64; 4];
            let received = need!("t's receive of the players' calls", receive_numbers(self.turns, &mut numbers, &mut []));
            if received.reply == NO_HANDLE {
                fail!("a fault message arrived where t waits for the players' calls, for unit {}", numbers[0]);
            }
            if let Some(who) = self.ids.iter().position(|&id| id == received.stamp.unit) {
                if expected.is_some_and(|expected| expected != who) || numbers[0] != who as u64 {
                    fail!("{} called t when it was not its turn, at call {call}", NAMES[who]);
                }
                return Ok((who, received.reply));
            }
            let _ = reply_numbers(received.reply, &[]);
            if received.stamp.unit != self.knocker || numbers[0] != KNOCK {
                fail!("a call of unit {}, no player, arrived where t waits for the players' calls", received.stamp.unit);
            }
            knocks += 1;
            if knocks >= 20 {
                let who = expected.unwrap_or(0);
                let page = self.pages[who];
                fail!(
                    "{} did not come back from call {call} in 10 s: t reads it as {} with {} threads waiting, stage {}, in step {} of call {}, its draw {} and place {}; it met {:#x}",
                    NAMES[who],
                    crate::state_name(self.units[who]),
                    facts_of(self.units[who]).map(|facts| facts.waiting).unwrap_or(99),
                    page.get(slot::STAGE),
                    page.get(slot::CURRENT),
                    page.get(slot::CURRENT + 1),
                    page.get(slot::CURRENT + 2),
                    page.get(slot::CURRENT + 3),
                    page.get(at::ODD)
                );
            }
        }
    }
}
