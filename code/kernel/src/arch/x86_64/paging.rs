//! Page tables: the kernel's own, built once, and a unit's address space.
//!
//! Tables are reached through the direct map. A unit's space shares the kernel's upper half,
//! which no entry lets ring 3 reach (FS-16), and the kernel never touches a unit's addresses:
//! what a unit passes is copied by walking its tables (FS-53), so SMAP is never lifted.

use super::{BOOT_MAPPED, DIRECT, KERNEL_BASE, PAGE, Single, USER_END, USER_START};
use core::arch::asm;
use core::cell::Cell;

const PRESENT: u64 = 1;
const WRITABLE: u64 = 1 << 1;
const USER: u64 = 1 << 2;
const LARGE: u64 = 1 << 7;
const NO_EXECUTE: u64 = 1 << 63;
const ADDRESS: u64 = 0x000F_FFFF_FFFF_F000;

/// The kernel's top-level table: the upper half of every space.
static KERNEL_ROOT: Single<Cell<u64>> = Single::new(Cell::new(0));

fn table(frame: u64) -> *mut [u64; 512] {
    (DIRECT + frame) as *mut [u64; 512]
}

fn index(address: u64, level: u32) -> usize {
    (address >> (12 + 9 * level) & 511) as usize
}

fn active_root() -> u64 {
    let root: u64;
    // SAFETY: reading CR3 has no effect.
    unsafe { asm!("mov {}, cr3", out(reg) root, options(nomem, nostack, preserves_flags)) };
    root & ADDRESS
}

/// # Safety
/// `root` must be a top-level table that maps the kernel as the running one does.
unsafe fn activate_root(root: u64) {
    // SAFETY: the caller's.
    unsafe { asm!("mov cr3, {}", in(reg) root, options(nostack, preserves_flags)) };
}

/// The table an entry points to, made if absent. None when no frame could be had.
///
/// # Safety
/// `parent` must be a live page table reachable through the direct map.
unsafe fn next_table(parent: u64, slot: usize, flags: u64, frames: &mut dyn FnMut() -> Option<u64>) -> Option<u64> {
    // SAFETY: the caller's; a frame from `frames` is zeroed and owned by this table from here.
    unsafe {
        let entry = &mut (*table(parent))[slot];
        if *entry & PRESENT == 0 {
            *entry = frames()? | PRESENT | flags;
        }
        Some(*entry & ADDRESS)
    }
}

/// Builds the kernel's own tables and switches to them: the memory below `memory_end` that
/// `mapped` says is to be reached at the direct map, writable and never executable; the
/// image with its code read-only, its data not executable and the page below its stack
/// absent. Nothing is mapped one-to-one. `mapped` is asked of a range of whole pages, and
/// says no for a hole in the memory and for the kernel's own image: so the kernel's code
/// has no address at which it can be written, and what is no memory has none at all.
pub fn init_kernel(memory_end: u64, mapped: &dyn Fn(u64, u64) -> bool, frames: &mut dyn FnMut() -> Option<u64>) {
    let image = super::image();
    let mut take = || {
        let frame = frames().expect("no memory for the kernel's page tables");
        assert!(frame < BOOT_MAPPED);
        Some(frame)
    };
    let root = take().unwrap();
    // SAFETY: the tables are new frames reached through the boot code's direct map of the
    // first GiB (asserted above), and are not in use until the switch below.
    unsafe {
        let mut address = 0;
        while address < memory_end {
            const LARGE_PAGE: u64 = 2 << 20;
            let upper = next_table(root, index(DIRECT + address, 3), WRITABLE, &mut take).unwrap();
            let middle = next_table(upper, index(DIRECT + address, 2), WRITABLE, &mut take).unwrap();
            if mapped(address, address + LARGE_PAGE) {
                (*table(middle))[index(DIRECT + address, 1)] = address | PRESENT | WRITABLE | LARGE | NO_EXECUTE;
            } else {
                // Not all of it is to be reached: page by page, what is.
                let pages = (0..512).map(|page| address + page * PAGE);
                for page in pages.filter(|&page| mapped(page, page + PAGE)) {
                    let lower = next_table(middle, index(DIRECT + page, 1), WRITABLE, &mut take).unwrap();
                    (*table(lower))[index(DIRECT + page, 0)] = page | PRESENT | WRITABLE | NO_EXECUTE;
                }
            }
            address += LARGE_PAGE;
        }
        let mut address = image.text;
        while address < image.end {
            let flags = if address < image.rodata {
                Some(0)
            } else if address < image.data {
                Some(NO_EXECUTE)
            } else if address < image.data_end || address >= image.stack_bottom {
                Some(WRITABLE | NO_EXECUTE)
            } else {
                None // the page below the stack
            };
            if let Some(flags) = flags {
                let upper = next_table(root, index(address, 3), WRITABLE, &mut take).unwrap();
                let middle = next_table(upper, index(address, 2), WRITABLE, &mut take).unwrap();
                let lower = next_table(middle, index(address, 1), WRITABLE, &mut take).unwrap();
                (*table(lower))[index(address, 0)] = (address - KERNEL_BASE) | PRESENT | flags;
            }
            address += PAGE;
        }
        KERNEL_ROOT.set(root);
        // SAFETY: the new tables map the running code, its data and stack at the addresses
        // they run at, and the direct map over everything the boot tables mapped.
        activate_root(root);
    }
}

pub enum MapError {
    NoMemory,
    Taken,
}

/// A unit's address space.
pub struct Space {
    root: Cell<u64>,
}

impl Space {
    pub const fn empty() -> Space {
        Space { root: Cell::new(0) }
    }

    /// Gives the space its top-level table, with the kernel's half. False when no frame
    /// could be had.
    pub fn init(&self, frames: &mut dyn FnMut() -> Option<u64>) -> bool {
        let Some(root) = frames() else { return false };
        // SAFETY: `root` is a new zeroed frame; the kernel's table is live, and its upper
        // half never changes after `init_kernel`, so the copy stays true.
        unsafe {
            let kernel = &*table(KERNEL_ROOT.get());
            (&mut (*table(root)))[256..].copy_from_slice(&kernel[256..]);
        }
        self.root.set(root);
        true
    }

    fn valid(address: u64) -> bool {
        address % PAGE == 0 && (USER_START..USER_END).contains(&address)
    }

    /// The entry for `address` in the lowest table, when the tables down to it exist.
    fn entry(&self, address: u64) -> Option<*mut u64> {
        let mut at = self.root.get();
        if at == 0 || address >= USER_END {
            return None;
        }
        for level in [3, 2, 1] {
            // SAFETY: `at` is a table this space owns, reached through the direct map.
            let entry = unsafe { (*table(at))[index(address, level)] };
            if entry & PRESENT == 0 {
                return None;
            }
            at = entry & ADDRESS;
        }
        // SAFETY: as above; the pointer stays inside the table.
        Some(unsafe { &raw mut (*table(at))[index(address, 0)] })
    }

    /// How many page tables mapping `count` pages from `address` on would add to the space:
    /// asked once for each lowest table the range touches, not for each page. The range is
    /// the caller's to have checked: whole pages, all of them a unit's.
    pub fn tables_for(&self, address: u64, count: usize) -> u64 {
        const TABLE: u64 = 512 * PAGE;
        let end = address + count as u64 * PAGE;
        let mut missing = 0;
        let mut at = address;
        while at < end {
            let mut table_at = Some(self.root.get());
            for level in [3, 2, 1] {
                // SAFETY: a table of this space, reached through the direct map.
                let entry = table_at.map(|table_at| unsafe { (*table(table_at))[index(at, level)] });
                table_at = entry.filter(|entry| entry & PRESENT != 0).map(|entry| entry & ADDRESS);
                // Counted once: where the range enters the table.
                if table_at.is_none() && (at == address || (1..level).all(|lower| index(at, lower) == 0)) {
                    missing += 1;
                }
            }
            at = (at & !(TABLE - 1)) + TABLE;
        }
        missing
    }

    /// Whether a page is mapped at `address`.
    pub fn present(&self, address: u64) -> bool {
        // SAFETY: `entry` points into a table of this space.
        self.entry(address).is_some_and(|entry| unsafe { *entry } & PRESENT != 0)
    }

    /// Maps one page for the unit: readable, writable if `write`, executable if `execute`,
    /// and never both (FS-52). `frame` must be a page of a `Pages` that outlives the mapping.
    pub fn map(&self, address: u64, frame: u64, write: bool, execute: bool, frames: &mut dyn FnMut() -> Option<u64>)
    -> Result<(), MapError> {
        assert!(!(write && execute) && self.root.get() != 0);
        if !Self::valid(address) {
            return Err(MapError::Taken);
        }
        let mut at = self.root.get();
        let mut result = Ok(());
        for level in [3, 2, 1] {
            // SAFETY: `at` is a table of this space; new tables are zeroed frames.
            match unsafe { next_table(at, index(address, level), WRITABLE | USER, frames) } {
                Some(next) => at = next,
                None => {
                    result = Err(MapError::NoMemory);
                    break;
                }
            }
        }
        result?;
        // SAFETY: `at` is the lowest table for `address`.
        let entry = unsafe { &mut (*table(at))[index(address, 0)] };
        if *entry & PRESENT != 0 {
            return Err(MapError::Taken);
        }
        *entry = frame
            | PRESENT
            | USER
            | if write { WRITABLE } else { 0 }
            | if execute { 0 } else { NO_EXECUTE };
        Ok(())
    }

    /// Removes one page's mapping. True when there was one.
    pub fn unmap(&self, address: u64) -> bool {
        let Some(entry) = self.entry(address) else { return false };
        // SAFETY: `entry` points into a table of this space.
        unsafe {
            if *entry & PRESENT == 0 {
                return false;
            }
            *entry = 0;
            if active_root() == self.root.get() {
                asm!("invlpg [{}]", in(reg) address, options(nostack, preserves_flags));
            }
        }
        true
    }

    /// The frame behind a unit's address, if the unit may read it, or write it when `write`.
    fn frame(&self, address: u64, write: bool) -> Option<u64> {
        let entry = self.entry(address)?;
        // SAFETY: `entry` points into a table of this space.
        let entry = unsafe { *entry };
        let needed = PRESENT | USER | if write { WRITABLE } else { 0 };
        (entry & needed == needed).then_some(entry & ADDRESS)
    }

    /// Copies from the unit's memory. False, with `buffer` in an unknown state, when any of
    /// it is not the unit's to read (FS-47).
    pub fn copy_in(&self, address: u64, buffer: &mut [u8]) -> bool {
        self.copy(address, buffer.as_mut_ptr(), buffer.len(), false)
    }

    /// Copies into the unit's memory. False when any of it is not the unit's to write;
    /// what came before that page has been written.
    pub fn copy_out(&self, address: u64, buffer: &[u8]) -> bool {
        self.copy(address, buffer.as_ptr().cast_mut(), buffer.len(), true)
    }

    /// Whether all of a range is the unit's to write: what `copy_out` of as many bytes
    /// there would need. A range of no bytes is, wherever it is.
    pub fn writable(&self, address: u64, length: usize) -> bool {
        let mut done = 0;
        while done < length {
            let Some(at) = address.checked_add(done as u64) else { return false };
            if self.frame(at & !(PAGE - 1), true).is_none() {
                return false;
            }
            done += PAGE as usize - (at % PAGE) as usize;
        }
        true
    }

    fn copy(&self, address: u64, buffer: *mut u8, length: usize, out: bool) -> bool {
        let mut done = 0;
        while done < length {
            let Some(at) = address.checked_add(done as u64) else { return false };
            let Some(frame) = self.frame(at & !(PAGE - 1), out) else { return false };
            let offset = (at % PAGE) as usize;
            let count = (PAGE as usize - offset).min(length - done);
            // SAFETY: `frame` is a page the unit's tables map for the unit, so it is a data
            // page of a live `Pages`, never a kernel object; `offset + count` stays in it.
            // `buffer` is valid for `length` bytes, and is written only when `out` is false.
            unsafe {
                let page = (DIRECT + frame) as *mut u8;
                if out {
                    core::ptr::copy_nonoverlapping(buffer.add(done), page.add(offset), count);
                } else {
                    core::ptr::copy_nonoverlapping(page.add(offset), buffer.add(done), count);
                }
            }
            done += count;
        }
        true
    }

    /// Makes this the space the processor uses.
    pub fn activate(&self) {
        let root = self.root.get();
        assert!(root != 0);
        if active_root() != root {
            // SAFETY: the root was made by `init`, with the kernel's half.
            unsafe { activate_root(root) };
        }
    }

    /// Gives back some of the tables: those under one middle table and it, or an upper
    /// table that has none left, or at last the top one. True when all are given back. What
    /// was mapped is no longer; the frames mapped are their owners' to free. Each call is one
    /// step of bounded size (FS-56): the space is of a unit that runs no more.
    pub fn destroy_step(&self, free: &mut dyn FnMut(u64)) -> bool {
        let root = self.root.get();
        if root == 0 {
            return true;
        }
        if active_root() == root {
            // SAFETY: the kernel's own table maps the kernel, and nothing of a unit.
            unsafe { activate_root(KERNEL_ROOT.get()) };
        }
        // SAFETY: the tables are this space's alone and no longer in use by the processor;
        // an entry is cleared when what it names is given back.
        unsafe {
            for upper in &mut (&mut (*table(root)))[..256] {
                if *upper & PRESENT == 0 {
                    continue;
                }
                for middle in &mut *table(*upper & ADDRESS) {
                    if *middle & PRESENT == 0 {
                        continue;
                    }
                    for &lower in &*table(*middle & ADDRESS) {
                        if lower & PRESENT != 0 {
                            free(lower & ADDRESS);
                        }
                    }
                    free(*middle & ADDRESS);
                    *middle = 0;
                    return false;
                }
                free(*upper & ADDRESS);
                *upper = 0;
                return false;
            }
        }
        self.root.set(0);
        free(root);
        true
    }
}
