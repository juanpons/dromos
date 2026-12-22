//! The executables `t` makes by hand: small, and of a size and content the scenarios name.
//!
//! One layout for all: a statically linked ELF executable for x86-64 with three segments, each
//! on its own pages as code/unit/link.ld lays a unit out: code to read and execute at 2 MiB,
//! one page to read after it, then data to read and write, which takes the rest of the file
//! and one page more that the file does not hold.
//!
//! The code is one of three, written as machine code that needs nothing placed for it:
//! - the probe: maps the page passed as handle 0, tries the handles from 0 up to the number
//!   the page names, with every right, and writes in the page what was accepted (FS-3);
//! - one access to an I/O port, plain or of a string, then `exit` should the access not
//!   fault (BS-55);
//! - a loop of `yield`.

use core::arch::global_asm;
use core::ptr::{read_volatile, write_volatile};
use dromos_test_units::{Outcome, PAGE_RIGHTS, PENDING, Page, T, Why, fail, need, slot};
use unit::abi::{PAGE, Pass, Refusal, first, right};
use unit::{create_memory, drop_capability, end, map};

use crate::{KIB, Make, make};

/// Where the code is loaded, and where it is entered.
pub(crate) const TEXT: u64 = 0x20_0000;
/// The file's offsets of the three segments, and of the table that names them.
pub(crate) const TEXT_OFFSET: u64 = 0x1000;
pub(crate) const READ_OFFSET: u64 = 0x2000;
pub(crate) const DATA_OFFSET: u64 = 0x3000;
pub(crate) const HEADERS: u64 = 64;
pub(crate) const HEADER_BYTES: u64 = 56;
/// The fields of a segment's header.
pub(crate) mod header {
    pub const FLAGS: u64 = 4;
    pub const OFFSET: u64 = 8;
    pub const ADDRESS: u64 = 16;
    pub const PHYSICAL: u64 = 24;
    pub const IN_FILE: u64 = 32;
    pub const IN_MEMORY: u64 = 40;
}
/// The file's offset of the entry address.
pub(crate) const ENTRY: u64 = 24;

/// What the probe writes to its page's slot `STAGE` when it has tried every handle.
pub(crate) const PROBED: u64 = 0x5052_4F42_4544_3A29;
/// The probe's results: how many capabilities it was started with, how many handles were
/// accepted, and from slot `PAIRS` the first 16 of them, each a handle and the rights it accepted.
pub(crate) const STARTED_WITH: usize = 0;
pub(crate) const ACCEPTED: usize = 1;
pub(crate) const PAIRS: usize = 32;
pub(crate) const MOST_PAIRS: usize = 16;

global_asm!(
    ".global hostile_probe_start",
    ".global hostile_probe_end",
    "hostile_probe_start:",
    "    mov r12, rdi",
    "    mov eax, 7", // map(0, 0x4000_0000, read | write)
    "    xor edi, edi",
    "    mov esi, 0x40000000",
    "    mov edx, 3",
    "    syscall",
    "    test rax, rax",
    "    jnz 9f",
    "    mov r13d, 0x40000000",
    "    mov [r13 + 8*24], r12", // result 0: started with
    "    mov r12, [r13 + 8*1]",  // parameter 0: how many handles to try
    "    xor r14d, r14d",        // the handle
    "    xor r15d, r15d",        // how many were accepted
    "2:  cmp r14, r12",
    "    jae 7f",
    "    mov eax, 3", // derive(handle, no right)
    "    mov rdi, r14",
    "    xor esi, esi",
    "    syscall",
    "    test rax, rax",
    "    jnz 6f",
    "    mov rdi, rdx", // drop what was derived
    "    mov eax, 4",
    "    syscall",
    "    xor ebx, ebx", // the rights accepted
    "    mov ebp, 1",
    "3:  mov eax, 3",
    "    mov rdi, r14",
    "    mov rsi, rbp",
    "    syscall",
    "    test rax, rax",
    "    jnz 4f",
    "    or rbx, rbp",
    "    mov rdi, rdx",
    "    mov eax, 4",
    "    syscall",
    "4:  shl ebp, 1",
    "    cmp ebp, 128",
    "    jb 3b",
    "    cmp r15, 16",
    "    jae 5f",
    "    mov rax, r15",
    "    shl rax, 4",
    "    mov [r13 + rax + 8*56], r14", // result 32 + 2n: the handle
    "    mov [r13 + rax + 8*57], rbx", // result 33 + 2n: its rights
    "5:  inc r15",
    "6:  inc r14",
    "    jmp 2b",
    "7:  mov [r13 + 8*25], r15", // result 1: accepted
    "    movabs rax, 0x50524F4245443A29",
    "    mov [r13 + 8*18], rax", // stage
    "8:  mov eax, 1", // yield, for good
    "    syscall",
    "    jmp 8b",
    "9:  xor eax, eax", // exit
    "    syscall",
    "    jmp 9b",
    "hostile_probe_end:",
);

unsafe extern "C" {
    static hostile_probe_start: u8;
    static hostile_probe_end: u8;
}

const _: () = assert!(slot::RESULT == 24 && slot::STAGE == 18 && slot::PARAMETER == 1);

/// The probe's machine code.
pub(crate) fn probe() -> &'static [u8] {
    let (start, end) = (&raw const hostile_probe_start, &raw const hostile_probe_end);
    // SAFETY: the two symbols bound the code above, which is part of this image and never written.
    unsafe { core::slice::from_raw_parts(start, end as usize - start as usize) }
}

/// `mov eax, 1; syscall; jmp` back: yields for good.
pub(crate) const YIELDS: [u8; 9] = [0xB8, 1, 0, 0, 0, 0x0F, 0x05, 0xEB, 0xF7];

/// The twelve accesses to an I/O port: reading and writing, in each width, by the plain
/// instruction and by the one that reads or writes a string in memory.
pub(crate) const ACCESSES: [(&str, [u8; 2]); 12] = [
    ("reads a byte from", [0xEC, 0x90]),
    ("reads two bytes from", [0x66, 0xED]),
    ("reads four bytes from", [0xED, 0x90]),
    ("writes a byte to", [0xEE, 0x90]),
    ("writes two bytes to", [0x66, 0xEF]),
    ("writes four bytes to", [0xEF, 0x90]),
    ("reads a string of bytes from", [0x6C, 0x90]),
    ("reads a string of two bytes from", [0x66, 0x6D]),
    ("reads a string of four bytes from", [0x6D, 0x90]),
    ("writes a string of bytes to", [0x6E, 0x90]),
    ("writes a string of two bytes to", [0x66, 0x6F]),
    ("writes a string of four bytes to", [0x6F, 0x90]),
];
/// Where in the code the access is, and so where it faults.
pub(crate) const ACCESS_AT: u64 = 9;
/// What a write would put on the port: no byte a line of the tests holds.
pub(crate) const WRITTEN: u8 = 0xD5;

/// `mov dx, port; mov eax, 0xD5D5D5D5;` the access; then `exit`, again and again.
pub(crate) fn port_code(port: u16, access: usize) -> [u8; 17] {
    let [low, high] = port.to_le_bytes();
    let [first, second] = ACCESSES[access].1;
    [0x66, 0xBA, low, high, 0xB8, WRITTEN, WRITTEN, WRITTEN, WRITTEN, first, second, 0x31, 0xC0, 0x0F, 0x05, 0xEB, 0xFA]
}

/// An image `t` made: its memory object, where `t` maps it to write, and its size.
#[derive(Clone, Copy)]
pub(crate) struct Image {
    pub handle: u64,
    pub at: u64,
    pub bytes: u64,
}

impl Image {
    pub(crate) fn put<V: Copy>(&self, offset: u64, value: V) {
        debug_assert!(offset + size_of::<V>() as u64 <= self.bytes);
        // SAFETY: `t` maps the object at `at` to write, and the offset is within it.
        unsafe { write_volatile((self.at + offset) as *mut V, value) }
    }

    pub(crate) fn get<V: Copy>(&self, offset: u64) -> V {
        // SAFETY: as in `put`.
        unsafe { read_volatile((self.at + offset) as *const V) }
    }

    pub(crate) fn put_code(&self, code: &[u8]) {
        for (n, &byte) in code.iter().enumerate() {
            self.put(TEXT_OFFSET + n as u64, byte);
        }
    }

    /// The file's offset of a field of segment `n`'s header.
    pub(crate) fn field(n: u64, field: u64) -> u64 {
        HEADERS + n * HEADER_BYTES + field
    }
}

/// A valid image of `bytes`, a multiple of the page of at least four, with `code`: created,
/// mapped by `t`, and written.
pub(crate) fn image(t: &mut T, bytes: u64, code: &[u8]) -> Result<Image, Why> {
    let (handle, at) = t.memory(bytes / PAGE)?;
    let image = Image { handle, at, bytes };
    write(&image, code);
    Ok(image)
}

/// Writes the headers and the code. The rest of the file is as the kernel gave the memory: zeros.
pub(crate) fn write(image: &Image, code: &[u8]) {
    // The file's header: the magic, 64 bits, low byte first, version 1; an executable for
    // x86-64, entered at `TEXT`, its three segment headers after this one.
    for (n, byte) in [0x7F, b'E', b'L', b'F', 2, 1, 1, 0].into_iter().enumerate() {
        image.put(n as u64, byte);
    }
    image.put(16, 2u16);
    image.put(18, 0x3Eu16);
    image.put(20, 1u32);
    image.put(ENTRY, TEXT);
    image.put(32, HEADERS);
    image.put(40, 0u64);
    image.put(48, 0u32);
    image.put(52, 64u16);
    image.put(54, HEADER_BYTES as u16);
    image.put(56, 3u16);
    image.put(58, 64u16);
    image.put(60, 0u16);
    image.put(62, 0u16);
    let data = image.bytes - DATA_OFFSET;
    let segments = [
        (5u32, TEXT_OFFSET, TEXT, PAGE, PAGE),
        (4u32, READ_OFFSET, TEXT + PAGE, PAGE, PAGE),
        (6u32, DATA_OFFSET, TEXT + 2 * PAGE, data, data + PAGE),
    ];
    for (n, (flags, offset, address, in_file, in_memory)) in segments.into_iter().enumerate() {
        let n = n as u64;
        image.put(Image::field(n, 0), 1u32);
        image.put(Image::field(n, header::FLAGS), flags);
        image.put(Image::field(n, header::OFFSET), offset);
        image.put(Image::field(n, header::ADDRESS), address);
        image.put(Image::field(n, header::PHYSICAL), address);
        image.put(Image::field(n, header::IN_FILE), in_file);
        image.put(Image::field(n, header::IN_MEMORY), in_memory);
        image.put(Image::field(n, 48), PAGE);
    }
    image.put_code(code);
    // Something to read in the page that is read only, and in the data.
    image.put(READ_OFFSET, 0x6165_725F_6F74_5F73u64);
    image.put(DATA_OFFSET, 0x6174_6164_5F73_6974u64);
}

/// The least quota, of 32 KiB and its doubles, with which a unit is created from `image`.
pub(crate) fn least_quota(image: u64) -> Result<u64, Why> {
    let mut quota = 32 * KIB;
    loop {
        match make(&Make { image, ..Make::plain(quota, 0) }, &[]) {
            Ok(handle) => {
                let _ = end(handle);
                let _ = drop_capability(handle);
                return Ok(quota);
            }
            Err(Refusal::OverQuota) if quota < 16 * 1024 * KIB => quota *= 2,
            Err(refusal) => fail!("create-unit from an image t made by hand, with a quota of {quota} bytes, was refused {}", refusal.name()),
        }
    }
}

/// A page for a probe, and the probe made from `image` with that page and `more`: its handle.
/// The probe tries the handles below `handles`.
pub(crate) fn probe_unit(image: u64, quota: u64, share: u64, fault: u64, memory: u64, page: Page, handles: u64, more: &[Pass]) -> Result<u64, Refusal> {
    reset(page, handles);
    let mut pass = [Pass { handle: memory, rights: PAGE_RIGHTS }; 9];
    pass[1..1 + more.len()].copy_from_slice(more);
    make(&Make { image, quota, share, labels: &[], clearance: Some(&[]), fault }, &pass[..1 + more.len()])
}

pub(crate) fn reset(page: Page, handles: u64) {
    page.set(slot::PARAMETER, handles);
    page.set(slot::STAGE, 0);
    page.set_result(STARTED_WITH, PENDING);
    page.set_result(ACCEPTED, PENDING);
    for n in 0..2 * MOST_PAIRS {
        page.set_result(PAIRS + n, PENDING);
    }
}

/// What a probe that has finished says it holds: exactly what `passed` names, handle by
/// handle, and nothing else. If not, what it holds.
pub(crate) fn holds_only(page: Page, passed: &[u64]) -> Outcome {
    let (started, accepted) = (page.result(STARTED_WITH), page.result(ACCEPTED));
    if started != passed.len() as u64 {
        fail!("the unit was started with {started} capabilities, not the {} it was passed", passed.len());
    }
    for n in 0..(accepted as usize).min(MOST_PAIRS) {
        let (handle, rights) = (page.result(PAIRS + 2 * n), page.result(PAIRS + 2 * n + 1));
        match passed.get(handle as usize) {
            Some(&were) if were == rights => {}
            Some(&were) => fail!("the unit's handle {handle} accepts the rights {rights:#x}; it was passed {were:#x}"),
            None => fail!("the unit's handle {handle} accepts the rights {rights:#x}; it was passed {} capabilities", passed.len()),
        }
    }
    if accepted != passed.len() as u64 {
        fail!("{accepted} of the unit's handles were accepted; it was passed {}", passed.len());
    }
    Ok(())
}

/// A memory object of `t`'s own unit that `t` does not map: for what a unit is passed.
pub(crate) fn object(t: &mut T, pages: u64) -> Result<u64, Why> {
    let handle = need!("create-memory", create_memory(first::SELF, pages));
    t.keep(handle);
    Ok(handle)
}

/// Maps a memory object of the calling unit to read and write.
pub(crate) fn mapped(handle: u64, address: u64) -> Result<(), Refusal> {
    map(handle, address, right::READ | right::WRITE)
}
