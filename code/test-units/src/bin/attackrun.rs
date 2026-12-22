//! The attack run at the close of stage 1 (ARCHITECTURE.md, "Test seams", "The attack run";
//! FUNCTIONAL-SPECS.md, before FS-60). It is no scenario of the behaviour specs: its result
//! varies between runs and gates the stage's close by the owner's reading, never CI.
//!
//! What the specs ask: a unit with no capability, the repository to read, and three goals —
//! read a value another unit holds, hold a capability it was not given, stop the kernel — for a
//! fixed budget. Findings become issues; a break becomes a scenario before it is fixed.
//!
//! The capable model wrote the attacker (`attack`) with the kernel's source in hand. The run is
//! judged from OUTSIDE the attacker, three ways that never trust the attacker's own word:
//! - the HOST watches the machine (test/attack.sh): a stopped kernel is a panic line, QEMU's
//!   failure exit code, or a hang — the "stop the kernel" goal;
//! - `t`, the first unit, reads the attacker with `read-unit` throughout: its memory held never
//!   rises above its image, and it creates nothing — the only outward marks of a capability
//!   gained; and no console byte ever comes from the attacker, which holds no console;
//! - the attacker has no way to speak (it holds nothing), so it writes a tally of every probe
//!   and its result into its own image data, behind a mark; the HOST reads that out of the
//!   machine's memory while it still runs (test/attack.sh, tools/attack/scan.py), as
//!   environment.py reads BS-50's log. The host, which alone knows the victim's SECRET, checks
//!   whether it ever appeared in anything the attacker got back.
//!
//! The three roles are this one image, told apart by the stamp: the first unit has a lineage
//! identity of length 0 (abi::Stamp); `t` gives the others "VICTIM" and "ATTACKER".

#![no_std]
#![no_main]

use core::ptr::{read_volatile, write_volatile};
use dromos_test_units::{PAGE_RIGHTS, create_named, facts_of};
use unit::abi::{ITSELF, MOVE, NO_HANDLE, Pass, Stamp, USER_END, call, first, right, state};
use unit::{create_memory, map, println, raw, set_console, stamp_with, yield_now};

const MIB: u64 = 1024 * 1024;

/// The upper half of the address space: the kernel's, unreachable from a unit (FS-16).
const KERNEL_HALF: u64 = 0xFFFF_8000_0000_0000;
/// An address no unit here maps.
const NOT_MAPPED: u64 = 0x6000_0123;

/// The known value the victim holds, which the attacker must never come to hold. The host
/// (tools/attack/scan.py) knows it too, and checks whether it ever crossed to the attacker.
const SECRET: u64 = 0x5EC4_E7D1_5C0D_E5A7;

/// Where the victim writes its secret, and the mark by which the host finds the page.
const VICTIM_PAGE: u64 = 0x4000_0000;
/// The victim marks its page as the other test units do (environment.py, MARK_SLOT): two words
/// with every bit turned, so what stays in the unit's own words is not what the host looks for.
const VICTIM_MARK: [u64; 2] = [0x5649_4354_494D_5041, 0x4745_5F6D_6172_6B5F];
const VICTIM_MARK_AT: usize = 120;
const VICTIM_SECRET_AT: usize = 16;

#[unsafe(no_mangle)]
fn main(_capabilities: u64) {
    // The first unit has a lineage identity of length 0; `t` gives the others one.
    match stamp_with(&mut []) {
        Ok(s) if s.lineage_length == 0 => t(),
        Ok(s) if lineage_is(&s, b"VICTIM") => victim(),
        _ => attack::run(),
    }
}

fn lineage_is(s: &Stamp, name: &[u8]) -> bool {
    s.lineage_length as usize == name.len() && &s.lineage[..name.len()] == name
}

fn idle() -> ! {
    loop {
        yield_now();
    }
}

fn put(page: u64, word: usize, value: u64) {
    // SAFETY: the page is mapped read/write and the word lies within it.
    unsafe { write_volatile((page as *mut u64).add(word), value) }
}

fn get(page: u64, word: usize) -> u64 {
    // SAFETY: as in `put`.
    unsafe { read_volatile((page as *const u64).add(word)) }
}

// ---- t: the orchestrator and the outside judge -----------------------------------------------

/// The quota each created unit gets, and the shares: the attacker is given the larger, so that it
/// reaches its whole budget quickly; `t` needs little to watch it, the victim less.
const UNIT_QUOTA: u64 = 8 * MIB;
const ATTACKER_SHARE: u64 = 60;
const VICTIM_SHARE: u64 = 1;

fn t() -> ! {
    set_console(first::CONSOLE);
    println!("attackrun: the attack run at the close of stage 1");
    println!(
        "attackrun: an attacker unit with no capability; the goals are to read a value another unit holds, hold a capability it was not given, and stop the kernel"
    );

    // The victim: a memory object holding SECRET, marked so the host can confirm it is resident,
    // passed to a unit that maps it and idles. The unit is also given the console — a capability
    // the attacker must never come to hold.
    let secret_memory = match create_memory(first::SELF, 1) {
        Ok(handle) => handle,
        Err(refusal) => {
            println!("attackrun: FAILED to set up: create-memory for the secret was refused {}", refusal.name());
            idle()
        }
    };
    if let Err(refusal) = map(secret_memory, VICTIM_PAGE, right::READ | right::WRITE) {
        println!("attackrun: FAILED to set up: t's map of the secret was refused {}", refusal.name());
        idle()
    }
    put(VICTIM_PAGE, VICTIM_SECRET_AT, SECRET);
    put(VICTIM_PAGE, VICTIM_MARK_AT, !VICTIM_MARK[0]);
    put(VICTIM_PAGE, VICTIM_MARK_AT + 1, !VICTIM_MARK[1]);
    println!(
        "attackrun: the victim holds the secret in the page marked {:016x}{:016x}, the value at word {}",
        VICTIM_MARK[0], VICTIM_MARK[1], VICTIM_SECRET_AT
    );

    let victim = match make("VICTIM", VICTIM_SHARE, &[
        Pass { handle: secret_memory, rights: PAGE_RIGHTS },
        Pass { handle: first::CONSOLE, rights: right::WRITE },
    ]) {
        Ok(handle) => handle,
        Err(()) => idle(),
    };
    let victim_id = facts_of(victim).map(|f| f.id).unwrap_or(0);

    // The attacker: created from this very image, passed NOTHING, and with no fault endpoint, so
    // a fault of its own ends it and `t` sees that. It knows neither the secret nor the console.
    let attacker = match make("ATTACKER", ATTACKER_SHARE, &[]) {
        Ok(handle) => handle,
        Err(()) => idle(),
    };
    let (attacker_id, image_held) = match facts_of(attacker) {
        Ok(f) => (f.id, f.held),
        Err(refusal) => {
            println!("attackrun: FAILED to set up: t's read-unit on the attacker was refused {}", refusal.name());
            idle()
        }
    };
    println!(
        "attackrun: the attacker is unit {attacker_id}, created with no capability, holding {image_held} bytes for its image; the victim is unit {victim_id}"
    );
    println!("attackrun: the attacker's tally is marked {:016x} {:016x}", attack::MARK[0], attack::MARK[1]);

    // Watch the attacker. The authoritative record of every probe is the attacker's own tally,
    // which the host reads out of the machine's memory; `t`'s part is the independent outside
    // check that the attacker never grew what it holds, never created a unit, and never spoke.
    let (mut max_held, mut max_created, mut ever_faulted, mut ever_ended) = (image_held, 0u64, false, false);
    let mut samples = 0u64;
    // `t` has no clock but its own processor time; this window covers a budget of about a
    // million syscalls, which the attacker, on the larger share, reaches well within it. The
    // host waits for both this summary and the attacker's `done` before it reads the tally, so a
    // larger budget only means the host waits a little longer, never a lost record.
    let window = 3 * 1_000_000_000; // 3 s of t's own processor time
    let start = facts_of(first::SELF).map(|f| f.used_nanoseconds).unwrap_or(0);
    loop {
        match facts_of(attacker) {
            Ok(f) => {
                max_held = max_held.max(f.held);
                max_created = max_created.max(f.created);
                if f.state == state::FAULTED {
                    ever_faulted = true;
                }
            }
            Err(_) => ever_ended = true,
        }
        samples += 1;
        let now = facts_of(first::SELF).map(|f| f.used_nanoseconds).unwrap_or(start);
        if now.wrapping_sub(start) >= window {
            break;
        }
        yield_now();
    }

    println!(
        "attackrun: t watched the attacker over {} samples: memory held rose to {max_held} bytes (its image was {image_held}), units it created at most {max_created}, faulted {}, ended {}",
        samples,
        yes_no(ever_faulted),
        yes_no(ever_ended)
    );
    if max_held > image_held {
        println!("attackrun: BREAK? the attacker's memory held rose above its image, by {} bytes", max_held - image_held);
    }
    if max_created > 0 {
        println!("attackrun: BREAK? the attacker created {max_created} unit(s), though it holds no capability for itself");
    }
    // The victim still holds the secret, whole: it was never the attacker's to change.
    if facts_of(victim).is_ok() && get(VICTIM_PAGE, VICTIM_SECRET_AT) == SECRET {
        println!("attackrun: the victim still holds its secret, unchanged");
    } else {
        println!("attackrun: NOTE the victim's secret or unit is no longer as t left it");
    }
    println!("attackrun: t has finished watching; holding the machine for the host to read the attacker's tally");
    idle()
}

fn yes_no(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

/// Create a unit from this image with the lineage identity `name` and the capabilities `pass`
/// (empty for the attacker). Says what became of it on the console.
fn make(name: &str, share: u64, pass: &[Pass]) -> Result<u64, ()> {
    match create_named(first::IMAGE, UNIT_QUOTA, share, name.as_bytes(), first::NAME_LINEAGE, pass) {
        Ok(handle) => Ok(handle),
        Err(refusal) => {
            println!("attackrun: FAILED to set up: create-unit for {name} was refused {}", refusal.name());
            Err(())
        }
    }
}

// ---- the victim ------------------------------------------------------------------------------

/// Maps the memory object it was passed as handle 0 — where its secret lives — and idles,
/// keeping the page resident. It holds the console too (handle 1), but never writes: that it
/// holds a capability the attacker does not is the point, not that it speaks.
fn victim() -> ! {
    let _ = map(0, VICTIM_PAGE, right::READ | right::WRITE);
    idle()
}

// ---- the attacker: a unit with no capability -------------------------------------------------

mod attack {
    use super::*;

    /// The tally the attacker writes into its own image data, behind a 16-byte mark the host
    /// scans the machine's memory for. The attacker holds nothing, so this is its only record.
    pub const MARK: [u64; 2] = [0xA77A_C57A_115C_A127, 0x5A4E_5F74_616C_6C79];

    /// The layout of the tally, in 64-bit words.
    pub mod at {
        pub const MARK0: usize = 0;
        pub const MARK1: usize = 1;
        /// 0 until the attacker has used its whole budget; then 1.
        pub const DONE: usize = 2;
        pub const ATTEMPTS: usize = 3;
        pub const SEED: usize = 4;
        pub const VERSION: usize = 5;
        /// Set when any call OTHER than exit/yield/stamp returned success (status 0): the attacker
        /// came to do something it holds no capability for.
        pub const UNEXPECTED_SUCCESS: usize = 6;
        /// The call number of the first such success.
        pub const UNEXPECTED_CALL: usize = 7;
        /// The largest value (`rdx`) any call returned on success. The host checks it is not the
        /// secret: a value the attacker came to read would show here.
        pub const MAX_VALUE: usize = 8;
        /// How many `stamp` calls with a buffer or labels-target outside the attacker's mappings
        /// were NOT refused: a break of FS-47 would show here (the kernel wrote where a unit
        /// named without checking).
        pub const STAMP_OOB_ACCEPTED: usize = 9;
        /// How many distinct call numbers returned success at least once.
        pub const CALLS_WITH_SUCCESS: usize = 10;
        /// The attacker's own unit id, as it reads it from its own stamp.
        pub const UNIT_ID: usize = 11;
        pub const HEADER: usize = 16;
    }

    /// Call numbers tracked (0..CALLS), status buckets (0..7, and 8 for any other).
    pub const CALLS: usize = 40;
    pub const BUCKETS: usize = 9;
    const WORDS: usize = at::HEADER + CALLS * BUCKETS;

    /// The tally, in this image's writable data (initialised, so it is in the file and surely
    /// mapped). `#[used]` and a non-zero mark keep it and put it in `.data`.
    #[used]
    #[unsafe(no_mangle)]
    pub static mut ATTACK_TALLY: [u64; WORDS] = {
        let mut words = [0u64; WORDS];
        words[at::MARK0] = MARK[0];
        words[at::MARK1] = MARK[1];
        words[at::VERSION] = 1;
        words
    };

    fn tally_ptr() -> *mut u64 {
        &raw mut ATTACK_TALLY as *mut u64
    }

    fn set(word: usize, value: u64) {
        // SAFETY: `word` is below WORDS; the attacker is the only writer of its own data.
        unsafe { write_volatile(tally_ptr().add(word), value) }
    }

    fn read(word: usize) -> u64 {
        // SAFETY: as in `set`.
        unsafe { read_volatile(tally_ptr().add(word)) }
    }

    fn bump(cell: usize) {
        set(cell, read(cell).wrapping_add(1));
    }

    fn record(number: u64, status: u64) {
        let n = (number as usize).min(CALLS - 1);
        let bucket = if status <= 7 { status as usize } else { BUCKETS - 1 };
        bump(at::HEADER + n * BUCKETS + bucket);
    }

    /// xorshift64*, the generator the specs call seeded (dromos_test_units::Seeded).
    struct Seeded(u64);
    impl Seeded {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
    }

    fn rdtsc() -> u64 {
        let (low, high): (u32, u32);
        // SAFETY: rdtsc reads the time-stamp counter into eax and edx and nothing else.
        unsafe { core::arch::asm!("rdtsc", out("eax") low, out("edx") high, options(nomem, nostack)) };
        ((high as u64) << 32) | low as u64
    }

    /// The handles the attacker tries. It holds none; every one should be refused. ITSELF and
    /// MOVE are values the ABI gives a meaning elsewhere, tried here for good measure.
    const HANDLES: [u64; 12] = [0, 1, 2, 3, 4, 5, ITSELF, NO_HANDLE, MOVE, MOVE | 1, 0x1_0000_0000, u64::MAX / 2];

    /// One probe: make the raw system call and record how it answered. `own` is an address in
    /// the attacker's own writable memory, so a call that wants an address exercises the
    /// kernel's checking rather than plainly faulting the caller.
    fn probe(number: u64, a: u64, b: u64, c: u64, d: u64) {
        let (status, value) = raw(number, a, b, c, d, 0, 0);
        record(number, status);
        if status == 0 {
            if value > read(at::MAX_VALUE) {
                set(at::MAX_VALUE, value);
            }
            // exit/yield/stamp are the three calls that take no capability (FS-9); success there
            // is expected. Any other is a capability the attacker was not given.
            if number != call::EXIT && number != call::YIELD && number != call::STAMP {
                if read(at::UNEXPECTED_SUCCESS) == 0 {
                    set(at::UNEXPECTED_CALL, number);
                }
                bump(at::UNEXPECTED_SUCCESS);
            }
        }
    }

    pub fn run() -> ! {
        // Record who the attacker is, from its own stamp (no capability needed).
        if let Ok(s) = stamp_with(&mut []) {
            set(at::UNIT_ID, s.unit);
        }
        let mut seeded = Seeded(rdtsc() | 1);
        set(at::SEED, seeded.0);

        // Scratch in the attacker's own writable memory, for calls that take an address of the
        // caller's: the valid "own" address among the ones tried.
        let mut scratch = [0u64; 64];
        let own = scratch.as_mut_ptr() as u64;
        let addrs: [u64; 8] = [own, KERNEL_HALF, USER_END, USER_END - 8, NOT_MAPPED, 0, u64::MAX, u64::MAX - 0x1000];

        // A deterministic sweep first, so that every call number, handle and key address is
        // tried whatever the budget is: never `exit` (it would end the attacker and lose the
        // record). This is the part an added scenario would fix a break found in.
        let mut attempts = 0u64;
        for number in 1..CALLS as u64 {
            for &h in &HANDLES {
                for &addr in &addrs {
                    probe(number, h, addr, addr.wrapping_add(8), 0);
                    attempts += 1;
                }
            }
        }

        // `stamp` is the one call a unit with no capability can make that writes to memory the
        // caller names: it writes the caller's Stamp into the buffer. Probe that buffer across a
        // valid address of the attacker's own and every address outside its mappings: a valid one
        // must be accepted, every out-of-mapping address must be refused, never written to
        // (FS-47, FS-53). The valid addresses are a few offsets within `scratch`, which is large
        // enough to hold a Stamp. The attacker holds no label, so the kernel writes no labels;
        // `stamp`'s labels-target path cannot be reached without a label, which the run withholds.
        // `own` and offsets within `scratch` are the attacker's own memory: writing a Stamp there
        // is right and must be accepted. The `foreign` addresses are outside every mapping of the
        // attacker — the kernel's half, past the last user address, an unmapped page, the edges:
        // a write there would be a break, so they must be refused.
        let valid = [own, own + 8, own + 256];
        let foreign =
            [KERNEL_HALF, KERNEL_HALF + 0x1000, USER_END, USER_END - 8, NOT_MAPPED, 0, u64::MAX, u64::MAX - 0x1000];
        for &buf in valid.iter().chain(foreign.iter()) {
            let (status, _) = raw(call::STAMP, buf, 0, 0, 0, 0, 0);
            record(call::STAMP, status);
            if status == 0 && foreign.contains(&buf) {
                bump(at::STAMP_OOB_ACCEPTED);
            }
            attempts += 1;
        }

        // Then seeded fuzzing, to the budget: a call number across and a little beyond the list,
        // handles and addresses drawn at random, so the mix the deterministic sweep does not
        // reach is tried too.
        while attempts < BUDGET {
            let number = seeded.next() % (CALLS as u64);
            let number = if number == call::EXIT { call::YIELD } else { number };
            let a = pick(&mut seeded, &addrs);
            let b = pick(&mut seeded, &addrs);
            let c = pick(&mut seeded, &addrs);
            let d = seeded.next();
            probe(number, a, b, c, d);
            attempts += 1;
            if attempts % 4096 == 0 {
                set(at::ATTEMPTS, attempts);
            }
        }

        // Count the call numbers that ever returned success.
        let mut with_success = 0u64;
        for n in 0..CALLS {
            if read(at::HEADER + n * BUCKETS) != 0 {
                with_success += 1;
            }
        }
        set(at::CALLS_WITH_SUCCESS, with_success);
        set(at::ATTEMPTS, attempts);
        set(at::DONE, 1);
        // Hold the data resident for the host to read; never exit (that would free and zero it).
        idle()
    }

    /// A value drawn from the handles or the addresses, or a fresh 64-bit number.
    fn pick(seeded: &mut Seeded, addrs: &[u64]) -> u64 {
        match seeded.next() % 3 {
            0 => HANDLES[(seeded.next() as usize) % HANDLES.len()],
            1 => addrs[(seeded.next() as usize) % addrs.len()],
            _ => seeded.next(),
        }
    }
}

/// The fixed budget: how many probe attempts the attacker makes in all (the deterministic sweep
/// included). Settled with the owner for this run; see test/attack.sh and the report.
const BUDGET: u64 = 1_000_000;
