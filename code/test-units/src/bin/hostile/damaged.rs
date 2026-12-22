//! BS-58 and BS-59: images that are not well formed.
//!
//! The valid image of 64 KiB is the probe (`images`): made from it and passed one page, a unit
//! tries every handle from 0 to 1,023 with every right and writes in the page what was
//! accepted. That is how "holds only what it was passed" is seen (FS-3).
//!
//! BS-58 changes 1 to 16 bytes of the image, seeded, 100,000 times. Half of the bytes are
//! drawn from the whole file, most of which no loader reads; half from the 1,216 bytes that
//! say something: the headers, the code, and the start of the two other segments. Each copy is
//! then refused, or makes a unit, which is passed one page and nothing else. Such a unit may
//! run code that is no longer the probe's. What `t` sees of it is one of:
//! - it reports as the probe does, and no byte of the probe's code or of the headers was
//!   changed: then it must hold its page and nothing else;
//! - it reports with its code or a header changed, which may be entered or loaded elsewhere, or faults, or ends itself, or says nothing for 20 ms:
//!   then what it wrote in the page says nothing, and `t` reads only that it created no unit
//!   and was given no more quota.
//! Each is ended, and when all are, `t` has given no quota away and has no unit more.
//!
//! A refusal is `bad-argument`. Two others are taken, and counted apart: `over-quota` and
//! `too-large`, which the kernel gives a copy whose headers still describe an image, of a
//! size its quota does not hold or larger than the kernel takes. BS-58 names `bad-argument`
//! alone; FS-58 asks that each be refused.
//!
//! BS-59's six images each have one defect, in some rows in more than one form; every form
//! must be refused `bad-argument`, with no unit made.

use core::sync::atomic::Ordering::Relaxed;
use dromos_test_units::{Outcome, Page, Seeded, T, Why, facts_of, fail, need, slot};
use unit::abi::{PAGE, Refusal, first, right, state};
use unit::{drop_capability, end, println, yield_now};

use crate::images::{self, ENTRY, HEADERS, HEADER_BYTES, Image, PROBED, READ_OFFSET, DATA_OFFSET, TEXT, TEXT_OFFSET, header};
use crate::{FAULT, FAULT_SEEN, KIB, MIB, UPPER_START, bystander_begins, bystander_ends, calibrate, rdtsc, role, seed_for, served};

/// The image's size, how many copies are damaged, and the most bytes changed in one. Fixed by
/// the scenario.
const IMAGE_BYTES: u64 = 64 * KIB;
const COPIES: u64 = 100_000;
const MOST_CHANGED: u64 = 16;
/// How many handles a unit made from the image tries: all of a table.
const HANDLES: u64 = 1024;
/// What a unit made from the image is given.
const UNIT_QUOTA: u64 = MIB;
const UNIT_SHARE: u64 = 50;
/// How long `t` waits for such a unit to report, fault or end, in milliseconds that pass.
const SAYS_NOTHING: u64 = 20;
/// The rights of the page the unit is passed.
const PAGE_PASSED: u64 = right::READ | right::WRITE | right::MAP;

/// The bytes of the file that say something: the headers, the code, and the first 64 bytes of
/// each of the two other segments.
fn telling(code: u64) -> [(u64, u64); 4] {
    [(0, HEADERS + 3 * HEADER_BYTES), (TEXT_OFFSET, code), (READ_OFFSET, 64), (DATA_OFFSET, 64)]
}

pub(crate) fn bs_58(t: &mut T) -> Outcome {
    let seed = seed_for(t, 58)?;
    let rate = calibrate(t)?;
    let code = images::probe();
    let image = images::image(t, IMAGE_BYTES, code)?;
    let (memory, page) = t.memory(1).map(|(handle, at)| (handle, Page(at)))?;
    let endpoint = served()?;
    let telling = telling(code.len() as u64);
    let telling_bytes: u64 = telling.iter().map(|(_, bytes)| bytes).sum();
    // The image as it is makes a unit that holds its page alone.
    let whole = need!(
        "create-unit from the valid image",
        images::probe_unit(image.handle, UNIT_QUOTA, UNIT_SHARE, endpoint, memory, page, HANDLES, &[])
    );
    let reported = t.wait(dromos_test_units::START_WAIT, || page.get(slot::STAGE) == PROBED)?;
    let _ = end(whole);
    let _ = drop_capability(whole);
    if !reported {
        fail!("the unit made from the valid image did not report what it holds");
    }
    images::holds_only(page, &[PAGE_PASSED])?;
    let before = need!("t's read-unit on itself", facts_of(first::SELF));
    let by = bystander_begins(t, role::BYSTANDER, 58, &[])?;
    let mut seeded = Seeded(seed);
    let (mut refused, mut too_large, mut reports, mut faulted, mut ended, mut silent, mut altered, mut too_long) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
    let mut taken = FAULT_SEEN.load(Relaxed);
    // Copies refused otherwise than the two refusals taken: how many, and the first.
    let mut otherwise = (0u64, Why::empty());
    for copy in 0..COPIES {
        // The damage: where, and what was there.
        let mut changed = [(0u64, 0u8); MOST_CHANGED as usize];
        let count = 1 + seeded.next() % MOST_CHANGED;
        for change in changed.iter_mut().take(count as usize) {
            let draw = seeded.next();
            let offset = if draw & 1 == 0 {
                (draw >> 1) % IMAGE_BYTES
            } else {
                let mut within = (draw >> 1) % telling_bytes;
                let mut offset = 0;
                for (start, bytes) in telling {
                    if within < bytes {
                        offset = start + within;
                        break;
                    }
                    within -= bytes;
                }
                offset
            };
            let was: u8 = image.get(offset);
            *change = (offset, was);
            image.put(offset, was ^ (1 + seeded.next() % 255) as u8);
        }
        let made = images::probe_unit(image.handle, UNIT_QUOTA, UNIT_SHARE, endpoint, memory, page, HANDLES, &[]);
        // Undone last change first: a byte may have been changed twice.
        for &(offset, was) in changed[..count as usize].iter().rev() {
            image.put(offset, was);
        }
        let damage = Damage(&changed[..count as usize]);
        match made {
            Err(Refusal::BadArgument) => refused += 1,
            Err(Refusal::OverQuota) => too_large += 1,
            Err(Refusal::TooLarge) => too_long += 1,
            Err(refusal) => {
                if otherwise.0 == 0 {
                    otherwise.1 = Why::new(format_args!("copy {copy} (seed {seed}), {damage}: create-unit was refused {}", refusal.name()));
                }
                otherwise.0 += 1;
            }
            Ok(unit) => {
                let until = rdtsc() + SAYS_NOTHING * rate;
                let facts = loop {
                    let facts = facts_of(unit);
                    let said = page.get(slot::STAGE) == PROBED || FAULT_SEEN.load(Relaxed) != taken;
                    if said || !matches!(&facts, Ok(facts) if facts.state == state::RUNNING) || rdtsc() > until {
                        break facts;
                    }
                    yield_now();
                };
                let outcome = (|| {
                    // The code, or the headers, which say what is loaded where and where it is entered.
                    let code_changed = damage.0.iter().any(|&(offset, _)| {
                        offset < HEADERS + 3 * HEADER_BYTES || (TEXT_OFFSET..TEXT_OFFSET + code.len() as u64).contains(&offset)
                    });
                    if page.get(slot::STAGE) == PROBED && code_changed {
                        // What a probe whose code was changed says, of more or of less, is not the probe's.
                        altered += 1;
                    } else if page.get(slot::STAGE) == PROBED {
                        reports += 1;
                        if let Err(why) = images::holds_only(page, &[PAGE_PASSED]) {
                            fail!("copy {copy} (seed {seed}), {damage}, made a unit that holds more than it was passed: {why}");
                        }
                    } else if FAULT_SEEN.load(Relaxed) != taken || matches!(&facts, Ok(facts) if facts.state == state::FAULTED) {
                        faulted += 1;
                    } else if facts.is_err() {
                        ended += 1;
                    } else {
                        silent += 1;
                    }
                    if let Ok(facts) = facts {
                        if facts.created != 0 || facts.quota != UNIT_QUOTA || facts.given != 0 || facts.held > UNIT_QUOTA {
                            fail!(
                                "copy {copy} (seed {seed}), {damage}, made a unit that t reads with {} units created, a quota of {}, {} given away and {} held: it was given {UNIT_QUOTA} and no image",
                                facts.created,
                                facts.quota,
                                facts.given,
                                facts.held
                            );
                        }
                    }
                    Ok(())
                })();
                let end_refused = match end(unit) {
                    Ok(()) | Err(Refusal::Ended) => None,
                    Err(refusal) => Some(refusal),
                };
                let _ = drop_capability(unit);
                // A fault message of this unit that came since is this unit's too.
                yield_now();
                taken = FAULT_SEEN.load(Relaxed);
                outcome?;
                if let Some(refusal) = end_refused {
                    fail!("copy {copy} (seed {seed}), {damage}: t's end of the unit it made was refused {}", refusal.name());
                }
            }
        }
    }
    println!(
        "\nhostile: BS-58 seed {seed}: of {COPIES} copies {refused} were refused bad-argument, {too_large} over-quota and {too_long} too-large; {} made a unit: {reports} whose code and headers were whole reported holding their page alone, {altered} reported with one of the two changed, {faulted} faulted, {ended} ended themselves, {silent} said nothing in {SAYS_NOTHING} ms",
        reports + altered + faulted + ended + silent
    );
    let _ = FAULT[0].load(Relaxed);
    // A unit that ended itself is taken apart at its own turns, and its quota is t's again a
    // little later: t waits for it.
    let extra = 1;
    t.wait(dromos_test_units::START_WAIT, || {
        matches!(facts_of(first::SELF), Ok(facts) if facts.created == before.created + extra && facts.given == before.given + crate::QUOTA)
    })?;
    let after = need!("t's read-unit on itself", facts_of(first::SELF));
    // The bystander is t's too: it is there before and after.
    if after.created != before.created + extra || after.given != before.given + crate::QUOTA {
        fail!(
            "t had {} units and had given {} bytes of quota before the copies; after them, the bystander made, {} units and {} bytes",
            before.created,
            before.given,
            after.created,
            after.given
        );
    }
    if otherwise.0 != 0 {
        fail!("{} copies were refused otherwise than bad-argument, over-quota or too-large; the first: {}", otherwise.0, otherwise.1);
    }
    if refused == 0 || reports == 0 {
        fail!("of {COPIES} copies {refused} were refused and {reports} made a unit that reported: one of the two never happened");
    }
    bystander_ends(t, &by)
}

/// The bytes changed in a copy, for a line.
struct Damage<'a>(&'a [(u64, u8)]);

impl core::fmt::Display for Damage<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "{} bytes changed, at {:#x}", self.0.len(), self.0[0].0)?;
        for (offset, _) in &self.0[1..] {
            write!(f, " {offset:#x}")?;
        }
        Ok(())
    }
}

/// What a row of BS-59 changes in the valid image: fields of 8 bytes, and of 4.
type Defect = (&'static str, &'static [(u64, u64)], &'static [(u64, u32)]);

const fn field(n: u64, field: u64) -> u64 {
    HEADERS + n * HEADER_BYTES + field
}

/// The rows, each with its forms.
const DEFECTS: [&[Defect]; 6] = [
    &[
        ("the read-only segment at the address of the code", &[(field(1, header::ADDRESS), TEXT), (field(1, header::PHYSICAL), TEXT)], &[]),
        ("the data beginning in the last page of the read-only segment", &[(field(2, header::ADDRESS), TEXT + PAGE), (field(2, header::PHYSICAL), TEXT + PAGE)], &[]),
    ],
    &[
        ("the data at the start of the kernel's half", &[(field(2, header::ADDRESS), UPPER_START + TEXT)], &[]),
        ("the data at 0xffffffff80200000", &[(field(2, header::ADDRESS), 0xFFFF_FFFF_8020_0000)], &[]),
        ("the code in the kernel's half, entered there", &[(field(0, header::ADDRESS), UPPER_START + TEXT), (ENTRY, UPPER_START + TEXT)], &[]),
    ],
    &[
        ("the data's size in memory reaching past the last address", &[(field(2, header::IN_MEMORY), 0xFFFF_FFFF_FFFF_F000)], &[]),
        ("the data in the last page of the address space, two pages long", &[(field(2, header::ADDRESS), 0xFFFF_FFFF_FFFF_F000), (field(2, header::IN_MEMORY), 2 * PAGE), (field(2, header::IN_FILE), 2 * PAGE)], &[]),
    ],
    &[
        ("the data 1 MiB long in a file of 64 KiB", &[(field(2, header::IN_FILE), MIB), (field(2, header::IN_MEMORY), MIB)], &[]),
        ("the data beginning one page before the file's end, two pages long", &[(field(2, header::OFFSET), IMAGE_BYTES - PAGE), (field(2, header::IN_FILE), 2 * PAGE), (field(2, header::IN_MEMORY), 2 * PAGE)], &[]),
        ("the data's offset in the file wrapping around", &[(field(2, header::OFFSET), 0xFFFF_FFFF_FFFF_F000), (field(2, header::IN_FILE), 2 * PAGE), (field(2, header::IN_MEMORY), 2 * PAGE)], &[]),
    ],
    &[
        ("the entry at 3 MiB, where no segment is", &[(ENTRY, 0x30_0000)], &[]),
        ("the entry at 0", &[(ENTRY, 0)], &[]),
        ("the entry one byte past the data", &[(ENTRY, TEXT + 2 * PAGE + IMAGE_BYTES - DATA_OFFSET + PAGE)], &[]),
    ],
    &[
        ("the code writable", &[], &[(field(0, header::FLAGS), 7)]),
        ("the data executable", &[], &[(field(2, header::FLAGS), 7)]),
        ("the data writable and executable but not readable", &[], &[(field(2, header::FLAGS), 3)]),
    ],
];

pub(crate) fn bs_59(t: &mut T, row: usize) -> Outcome {
    let image = images::image(t, IMAGE_BYTES, images::probe())?;
    let (memory, page) = t.memory(1).map(|(handle, at)| (handle, Page(at)))?;
    // A quota that holds the megabyte one form names: the refusal is then for the image alone.
    let create = |image: &Image| images::probe_unit(image.handle, 8 * MIB, UNIT_SHARE, unit::abi::NO_HANDLE, memory, page, HANDLES, &[]);
    // Without the defect the image makes a unit.
    let whole = need!("create-unit from the image without the defect", create(&image));
    t.keep_unit(whole);
    if !t.wait(dromos_test_units::START_WAIT, || page.get(slot::STAGE) == PROBED)? {
        fail!("the unit made from the image without the defect did not report what it holds");
    }
    images::holds_only(page, &[PAGE_PASSED])?;
    need!("t's end of the unit made from the image without the defect", end(whole));
    let before = need!("t's read-unit on itself", facts_of(first::SELF));
    for &(form, wide, narrow) in DEFECTS[row] {
        images::write(&image, images::probe());
        for &(offset, value) in wide {
            image.put(offset, value);
        }
        for &(offset, value) in narrow {
            image.put(offset, value);
        }
        let made = create(&image);
        let after = need!("t's read-unit on itself", facts_of(first::SELF));
        if let Ok(unit) = made {
            let _ = end(unit);
            let _ = drop_capability(unit);
        }
        match made {
            Err(Refusal::BadArgument) => {}
            Err(refusal) => fail!("the image with {form}: create-unit was refused {}, not bad-argument", refusal.name()),
            Ok(_) => fail!("the image with {form}: create-unit was accepted, and t then had {} units where it had {}", after.created, before.created),
        }
        if after.created != before.created || after.given != before.given || after.held != before.held {
            fail!(
                "the image with {form} was refused, but t then reads {} units created, {} bytes given and {} held, where it read {}, {} and {}",
                after.created,
                after.given,
                after.held,
                before.created,
                before.given,
                before.held
            );
        }
        println!("hostile: BS-59 the image with {form}: refused bad-argument, and no unit made");
    }
    Ok(())
}
