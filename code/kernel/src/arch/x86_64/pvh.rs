//! What the PVH boot protocol hands the kernel: `hvm_start_info`, its command line, the
//! memory map and the first module, which is the first unit's image. Everything here is read
//! through the direct map from physical addresses the loader wrote, so each is checked to lie
//! inside what is mapped before it is read.

use super::DIRECT;

const MAGIC: u32 = 0x336E_C578;
const RAM: u32 = 1;
const MAX_REGIONS: u64 = 128;

/// `hvm_start_info`, version 1.
#[repr(C)]
#[derive(Clone, Copy)]
struct Raw {
    magic: u32,
    version: u32,
    flags: u32,
    nr_modules: u32,
    modlist_paddr: u64,
    cmdline_paddr: u64,
    rsdp_paddr: u64,
    memmap_paddr: u64,
    memmap_entries: u32,
    reserved: u32,
}

/// `hvm_memmap_table_entry`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Region {
    pub addr: u64,
    pub size: u64,
    kind: u32,
    reserved: u32,
}

impl Region {
    pub fn is_ram(&self) -> bool {
        self.kind == RAM
    }
}

pub struct StartInfo {
    raw: Raw,
    mapped: u64,
}

fn inside(addr: u64, len: u64, mapped: u64) -> bool {
    addr != 0 && addr.checked_add(len).is_some_and(|end| end <= mapped)
}

/// `hvm_modlist_entry`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Module {
    paddr: u64,
    size: u64,
    cmdline_paddr: u64,
    reserved: u64,
}

impl StartInfo {
    /// The start info at `addr`, or none when it is outside `mapped` or lacks the magic number.
    ///
    /// # Safety
    /// Physical addresses below `mapped` must be readable through the direct map, and `addr`
    /// must be what the loader passed.
    pub unsafe fn read(addr: u64, mapped: u64) -> Option<StartInfo> {
        if !inside(addr, size_of::<Raw>() as u64, mapped) {
            return None;
        }
        // SAFETY: the range was checked above; the type is plain integers, valid for any bytes.
        let raw = unsafe { ((DIRECT + addr) as *const Raw).read_unaligned() };
        (raw.magic == MAGIC).then_some(StartInfo { raw, mapped })
    }

    /// The command line, copied into `buffer` and cut at its length; empty when there is none
    /// or it is not UTF-8.
    pub fn command_line<'a>(&self, buffer: &'a mut [u8]) -> &'a str {
        let addr = self.raw.cmdline_paddr;
        let mut len = 0;
        while len < buffer.len() && inside(addr.wrapping_add(len as u64), 1, self.mapped) {
            // SAFETY: the byte's address was checked to be mapped.
            let byte = unsafe { ((DIRECT + addr + len as u64) as *const u8).read() };
            if byte == 0 {
                break;
            }
            buffer[len] = byte;
            len += 1;
        }
        core::str::from_utf8(&buffer[..len]).unwrap_or("")
    }

    /// The memory map's regions; none when the loader gave no map (version 0) or it is not
    /// where it can be read.
    pub fn memory(&self) -> impl Iterator<Item = Region> + '_ {
        let addr = self.raw.memmap_paddr;
        let entries = if self.raw.version >= 1 { self.raw.memmap_entries as u64 } else { 0 };
        let entries = entries.min(MAX_REGIONS);
        let readable = inside(addr, entries * size_of::<Region>() as u64, self.mapped);
        (0..if readable { entries } else { 0 }).map(move |index| {
            let at = addr + index * size_of::<Region>() as u64;
            // SAFETY: the whole table was checked to be mapped; the type is plain integers.
            unsafe { ((DIRECT + at) as *const Region).read_unaligned() }
        })
    }

    /// The first module's physical address and size; none when the loader passed no module
    /// or its list is not where it can be read.
    pub fn module(&self) -> Option<(u64, u64)> {
        let addr = self.raw.modlist_paddr;
        if self.raw.nr_modules == 0 || !inside(addr, size_of::<Module>() as u64, self.mapped) {
            return None;
        }
        // SAFETY: the entry was checked to be mapped; the type is plain integers.
        let module = unsafe { ((DIRECT + addr) as *const Module).read_unaligned() };
        (module.size > 0 && module.paddr.checked_add(module.size).is_some()).then_some((module.paddr, module.size))
    }
}
