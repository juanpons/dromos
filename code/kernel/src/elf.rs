//! The image loader: reads the executable `create-unit` is given, trusting no field of it
//! (FS-58). It is the kernel's only parser. An image is a statically linked ELF executable
//! for x86_64; whatever is wrong with one is refused `bad-argument`.

use crate::arch::{PAGE, USER_END, USER_START};
use crate::mem::{Pages, Rc};
use crate::sched;
use crate::syscall::Stop;
use crate::unit::{SEGMENTS, Unit};
use abi::Refusal;

const HEADER: usize = 64;
const PROGRAM_HEADER: usize = 56;
const LOAD: u32 = 1;
const EXECUTE: u32 = 1;
const WRITE: u32 = 2;
/// The most a segment may occupy: no image needs more, and it bounds the loader's work.
const MOST_PAGES: u64 = 16 * 1024;

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().expect("eight bytes"))
}

/// Maps the image's segments into the unit, each with its own rights and never both
/// writable and executable (FS-52), and returns the entry address.
///
/// A page at a step (FS-56): each page of a segment is taken, filled from the file and
/// mapped in one step, and a tick may interrupt between two. Called again, it reads the
/// headers again, trusting them no more than the first time, and goes on from the pages the
/// unit has: a segment that has its pages is done. Whatever the image's holder writes into
/// it meanwhile, each page is mapped only as a header that passes every check says.
pub fn load(unit: &Rc<Unit>, image: &Pages) -> Result<u64, Stop> {
    let bad = Refusal::BadArgument;
    let size = (image.count() as u64) * PAGE;
    let mut header = [0u8; HEADER];
    if !image.read(0, &mut header) {
        return Err(bad.into());
    }
    // ELF, 64-bit, little-endian, version 1; an executable for x86_64.
    if header[0..7] != [0x7F, b'E', b'L', b'F', 2, 1, 1] || u16_at(&header, 16) != 2 || u16_at(&header, 18) != 0x3E {
        return Err(bad.into());
    }
    let entry = u64_at(&header, 24);
    let table = u64_at(&header, 32);
    let count = u16_at(&header, 56) as usize;
    if u16_at(&header, 54) as usize != PROGRAM_HEADER || count == 0 || count > 4 * SEGMENTS {
        return Err(bad.into());
    }

    let mut loaded = 0;
    let mut entry_found = false;
    for index in 0..count {
        let at = table.checked_add((index * PROGRAM_HEADER) as u64).ok_or(bad)?;
        let mut program = [0u8; PROGRAM_HEADER];
        if !image.read(usize::try_from(at).map_err(|_| bad)?, &mut program) {
            return Err(bad.into());
        }
        if u32_at(&program, 0) != LOAD {
            continue;
        }
        let flags = u32_at(&program, 4);
        let (offset, address) = (u64_at(&program, 8), u64_at(&program, 16));
        let (in_file, in_memory) = (u64_at(&program, 32), u64_at(&program, 40));
        if in_memory == 0 {
            continue;
        }
        let file_end = offset.checked_add(in_file).ok_or(bad)?;
        let end = address.checked_add(in_memory).ok_or(bad)?;
        if in_file > in_memory || file_end > size || address < USER_START || end > USER_END {
            return Err(bad.into());
        }
        let (write, execute) = (flags & WRITE != 0, flags & EXECUTE != 0);
        if write && execute || loaded == SEGMENTS {
            return Err(bad.into());
        }
        let first = address & !(PAGE - 1);
        let pages = (end.next_multiple_of(PAGE) - first) / PAGE;
        if pages > MOST_PAGES {
            return Err(Refusal::TooLarge.into());
        }
        // A page another segment or the stack occupies is refused by the mapping.
        while let Some(page) = unit.grow(loaded, first, pages as usize, write, execute)? {
            // What the file holds of this page: the part of it within the segment's bytes.
            let start = first + page as u64 * PAGE;
            let (from, to) = (start.max(address), (start + PAGE).min(address + in_file));
            let mut chunk = [0u8; 512];
            let mut done = from;
            while done < to {
                let length = (to - done).min(chunk.len() as u64) as usize;
                let in_image = (offset + (done - address)) as usize;
                if !image.read(in_image, &mut chunk[..length]) || !unit.fill(loaded, (done - first) as usize, &chunk[..length]) {
                    return Err(bad.into());
                }
                done += length as u64;
            }
            sched::step()?;
        }
        entry_found |= execute && (address..end).contains(&entry);
        loaded += 1;
    }
    if entry_found { Ok(entry) } else { Err(bad.into()) }
}
