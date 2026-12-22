//! Everything specific to the processor: the entry from the boot loader, the descriptor
//! tables, the ways in from a unit and the way out, the timer, and (in `paging`) the page
//! tables. With `mem`, the only place the kernel says `unsafe` (FS-61).

pub mod paging;
pub mod pvh;

use core::arch::{asm, global_asm};
use core::cell::{Cell, UnsafeCell};
use core::ops::Deref;

global_asm!(include_str!("boot.s"), options(att_syntax));
global_asm!(include_str!("entry.s"), options(att_syntax));

/// Where the kernel's image runs: its load address plus this.
pub const KERNEL_BASE: u64 = 0xFFFF_FFFF_8000_0000;
/// Where all physical memory is mapped, once.
pub const DIRECT: u64 = 0xFFFF_8000_0000_0000;
/// What `boot.s` maps of the direct map, until the kernel's own tables are in use.
pub const BOOT_MAPPED: u64 = 1 << 30;
pub const PAGE: u64 = 4096;
/// A unit's addresses.
pub const USER_START: u64 = 0x1_0000;
pub const USER_END: u64 = abi::USER_END;

const KERNEL_CODE: u64 = 0x08;
const USER_DATA: u64 = 0x18 | 3;
const USER_CODE: u64 = 0x20 | 3;
const TSS_SELECTOR: u16 = 0x28;

const FLAG_INTERRUPTS: u64 = 1 << 9;
/// The flags a unit may hold: carry, parity, adjust, zero, sign, direction, overflow.
const FLAGS_OF_A_UNIT: u64 = 0xCD5;

/// A value there is one of, on a kernel that runs on one processor and is never interrupted
/// but where it idles. Its contents are `Cell`s and `RefCell`s.
pub struct Single<T>(T);

// SAFETY: section 1 assumes one processor (#4), and the kernel runs with interrupts off
// except in `idle` and in `window`, whose interrupt handler (`trap_entry`, from the kernel)
// touches one `Cell` of its own and nothing else, whatever borrow is held meanwhile.
unsafe impl<T> Sync for Single<T> {}

impl<T> Single<T> {
    pub const fn new(value: T) -> Single<T> {
        Single(value)
    }
}

impl<T> Deref for Single<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

// SAFETY: the symbols are those `link.ld`, `boot.s` and `entry.s` define, with these types:
// addresses of the image's sections, the table of entry stubs, and the two entry points.
unsafe extern "C" {
    static __text_start: u8;
    static __rodata_start: u8;
    static __data_start: u8;
    static __data_end: u8;
    static __stack_bottom: u8;
    static __stack_top: u8;
    static __kernel_end: u8;
    static trap_stubs: [u64; 48];
    fn syscall_entry();
    fn resume(frame: *const Frame) -> !;
}

/// The kernel image's sections, as addresses in the upper half.
pub struct Image {
    pub text: u64,
    pub rodata: u64,
    pub data: u64,
    pub data_end: u64,
    pub stack_bottom: u64,
    pub stack_top: u64,
    pub end: u64,
}

pub fn image() -> Image {
    Image {
        text: &raw const __text_start as u64,
        rodata: &raw const __rodata_start as u64,
        data: &raw const __data_start as u64,
        data_end: &raw const __data_end as u64,
        stack_bottom: &raw const __stack_bottom as u64,
        stack_top: &raw const __stack_top as u64,
        end: &raw const __kernel_end as u64,
    }
}

/// A checksum (FNV-1a, 64 bits) of the kernel's code and constants: all that is mapped
/// read-only, from the start of the text to the start of the data. Nothing may change it
/// once the kernel runs (FS-16).
pub fn image_sum() -> u64 {
    let image = image();
    // SAFETY: the range lies inside the kernel's image, which the kernel's tables map
    // readable for as long as it runs; nothing writes there, so no reference conflicts.
    let bytes = unsafe { core::slice::from_raw_parts(image.text as *const u8, (image.data - image.text) as usize) };
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |sum, &byte| (sum ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01B3))
}

/// Called by `boot.s` in long mode, in the upper half, with the address of PVH's start info.
// SAFETY: the name is the one `boot.s` jumps to, and no other symbol of the kernel has it.
#[unsafe(no_mangle)]
extern "C" fn kernel_entry(start_info: u64) -> ! {
    crate::main(start_info)
}

pub fn outb(port: u16, value: u8) {
    // SAFETY: a write to an I/O port touches no memory; the kernel names only the ports of
    // the serial port, the interrupt controller, the timer and QEMU's exit device.
    unsafe { asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack, preserves_flags)) };
}

pub fn inb(port: u16) -> u8 {
    let value: u8;
    // SAFETY: as `outb`.
    unsafe { asm!("in al, dx", in("dx") port, out("al") value, options(nomem, nostack, preserves_flags)) };
    value
}

fn rdmsr(msr: u32) -> u64 {
    let (low, high): (u32, u32);
    // SAFETY: callers name registers every 64-bit processor has; reading has no effect.
    unsafe { asm!("rdmsr", in("ecx") msr, out("eax") low, out("edx") high, options(nomem, nostack, preserves_flags)) };
    (high as u64) << 32 | low as u64
}

/// # Safety
/// The register and value must be ones that leave the kernel's own execution valid.
unsafe fn wrmsr(msr: u32, value: u64) {
    // SAFETY: the caller's.
    unsafe {
        asm!("wrmsr", in("ecx") msr, in("eax") value as u32, in("edx") (value >> 32) as u32,
            options(nomem, nostack, preserves_flags));
    }
}

fn cpuid(leaf: u32, sub: u32) -> (u32, u32, u32, u32) {
    let (a, c, d): (u32, u32, u32);
    let b: u64;
    // SAFETY: `cpuid` exists on every 64-bit processor and changes only the four registers;
    // %rbx, which the compiler keeps for itself, is saved around it.
    unsafe {
        asm!("mov {saved}, rbx", "cpuid", "xchg {saved}, rbx",
            saved = out(reg) b, inout("eax") leaf => a, inout("ecx") sub => c, out("edx") d,
            options(nomem, nostack, preserves_flags));
    }
    (a, b as u32, c, d)
}

/// EFER.LMA: the processor reports that it runs in long mode.
pub fn long_mode_active() -> bool {
    rdmsr(0xC000_0080) & (1 << 10) != 0
}

pub fn halt() -> ! {
    loop {
        // SAFETY: stops the processor with interrupts off; nothing runs again.
        unsafe { asm!("cli", "hlt", options(nomem, nostack)) };
    }
}

/// The seams `abi::seam::KERNEL_FAULT` and `abi::seam::DOUBLE_FAULT`: the kernel faults in
/// its own code, on request, as a mistake of its own would make it (FS-49). Does not return:
/// each ends in `trap_entry`'s panic.
#[cfg(feature = "test-seams")]
pub fn fail(double: bool) -> ! {
    // SAFETY: none is claimed, and none is needed: this is the fault the seam asks for, in a
    // test build, and nothing of the kernel runs after it but the panic. Address 8 is mapped
    // in no space, a unit's addresses starting at `USER_START`. With the stack pointer at the
    // bottom of the kernel's stack the push goes to the page below it, which is never
    // mapped, as when the stack is outgrown; the processor cannot push the fault's frame
    // there either, and raises a double fault on the fault stack.
    unsafe {
        if double {
            asm!("mov rsp, {bottom}", "push rax", bottom = in(reg) image().stack_bottom, options(noreturn));
        }
        asm!("mov {value}, [{address}]", value = out(reg) _, address = in(reg) 8u64, options(nostack, readonly));
    }
    panic!("the kernel read an address nothing is mapped at");
}

/// Waits for the next interrupt, which is handled before this returns.
pub fn idle() {
    // SAFETY: interrupts are on only for the `hlt`; the handler (`trap_entry`, from the
    // kernel) only notes a tick of the timer in `TICKED`.
    unsafe { asm!("sti", "hlt", "cli", options(nomem, nostack)) };
}

/// Set by a tick of the timer that came while the kernel was at work or idling, until the
/// scheduler takes it.
static TICKED: Single<Cell<bool>> = Single::new(Cell::new(false));

/// Lets a pending interrupt in, between two steps of long work (FS-56): interrupts are on
/// for one instruction. True when a tick of the timer has come, now or since the last was
/// taken: the work is then to be left where it is, so that another unit can run.
pub fn window() -> bool {
    // SAFETY: as `idle`: the handler notes the tick and returns here, on this stack; it
    // touches nothing the interrupted work holds.
    unsafe { asm!("sti", "nop", "cli", options(nomem, nostack)) };
    TICKED.get()
}

/// Whether a tick came while the kernel worked or idled; it is taken by the asking.
pub fn take_tick() -> bool {
    TICKED.replace(false)
}

/// The seam `abi::seam::JUMP_TO_UNIT`: the kernel calls, in kernel mode, an address a unit
/// mapped. With SMEP the processor faults on the fetch, which is a panic (FS-53).
#[cfg(feature = "test-seams")]
pub fn jump_to(address: u64) {
    // SAFETY: none is claimed: this is the mistake the seam asks for, in a test build. The
    // processor refuses the fetch; if it did not, the unit's code would run and may return.
    unsafe { asm!("call {address}", address = in(reg) address, clobber_abi("C")) };
}

/// The seam `abi::seam::READ_UNIT_MEMORY`: the kernel reads a unit's address directly,
/// outside the routine that copies a checked argument. With SMAP that is a fault (FS-53).
#[cfg(feature = "test-seams")]
pub fn read_at(address: u64) -> u8 {
    // SAFETY: none is claimed, as in `jump_to`: the processor refuses the read.
    unsafe { (address as *const u8).read_volatile() }
}

#[repr(C, align(16))]
struct Aligned<T>(UnsafeCell<T>);

/// The descriptors: null, kernel code, kernel data, unit data, unit code, the task state.
static GDT: Single<Aligned<[u64; 7]>> = Single::new(Aligned(UnsafeCell::new([
    0,
    0x00AF_9A00_0000_FFFF,
    0x00CF_9200_0000_FFFF,
    0x00CF_F200_0000_FFFF,
    0x00AF_FA00_0000_FFFF,
    0,
    0,
])));
/// The task state: only the stack for entries from a unit, and one for the faults that must
/// not use the stack they happened on, each of which is a panic (FS-49). No I/O bitmap
/// (FS-55).
static TSS: Single<Aligned<[u8; 104]>> = Single::new(Aligned(UnsafeCell::new([0; 104])));
static IDT: Single<Aligned<[[u64; 2]; 256]>> = Single::new(Aligned(UnsafeCell::new([[0; 2]; 256])));
static FAULT_STACK: Single<Aligned<[u8; 8192]>> = Single::new(Aligned(UnsafeCell::new([0; 8192])));

#[repr(C, packed)]
struct TablePointer {
    limit: u16,
    base: u64,
}

fn require(present: bool, what: &str) {
    if !present {
        panic!("this processor lacks {what}");
    }
}

/// Sets the processor up for the kernel: its protections, the descriptor tables, the entry
/// for system calls and the timer. Refuses a processor without the protections (FS-52,
/// FS-53).
pub fn init() {
    let stack_top = image().stack_top;
    let fault_stack_top = FAULT_STACK.0.0.get() as u64 + 8192;
    let tss = TSS.0.0.get();
    let gdt = GDT.0.0.get();
    let idt = IDT.0.0.get();
    // The tables first, the interrupt table among them: from here on a fault of the kernel
    // is a panic that says so (FS-49), where before the table it resets the machine. What
    // comes before is the boot code, the serial port's set-up and one line written to it.
    // SAFETY: runs once, before any interrupt or unit, on the one processor. The tables are
    // statics that live for ever; the values are those the processor's manual prescribes.
    // The far return reloads %cs from the new table.
    unsafe {
        let tss = &mut *tss;

        tss[4..12].copy_from_slice(&stack_top.to_le_bytes()); // rsp0
        tss[36..44].copy_from_slice(&fault_stack_top.to_le_bytes()); // ist1
        tss[102..104].copy_from_slice(&104u16.to_le_bytes()); // no I/O bitmap
        let base = TSS.0.0.get() as u64;
        (*gdt)[5] = 103 | (base & 0xFF_FFFF) << 16 | 0x89 << 40 | (base >> 24 & 0xFF) << 56;
        (*gdt)[6] = base >> 32;
        let pointer = TablePointer { limit: 7 * 8 - 1, base: gdt as u64 };
        asm!("lgdt [{pointer}]", "push {code}", "lea {scratch}, [rip + 2f]", "push {scratch}", "retfq", "2:",
            "mov ds, {zero:x}", "mov es, {zero:x}", "mov ss, {zero:x}", "mov fs, {zero:x}", "mov gs, {zero:x}",
            "ltr {task:x}",
            pointer = in(reg) &pointer, code = in(reg) KERNEL_CODE, scratch = out(reg) _,
            zero = in(reg) 0u64, task = in(reg) TSS_SELECTOR as u64, options(preserves_flags));

        for (vector, &stub) in trap_stubs.iter().enumerate() {
            // An interrupt gate for the kernel's code segment, usable from ring 0 only.
            // A double fault, a non-maskable interrupt and a machine check run on the
            // fault stack: whatever stack they came on may be the reason for them, or a
            // unit's, where a system call has just entered.
            let ist = if vector == 8 || vector == 2 || vector == 18 { 1 } else { 0 };
            (*idt)[vector] = [
                stub & 0xFFFF | KERNEL_CODE << 16 | ist << 32 | 0x8E << 40 | (stub >> 16 & 0xFFFF) << 48,
                stub >> 32,
            ];
        }
        let pointer = TablePointer { limit: 256 * 16 - 1, base: idt as u64 };
        asm!("lidt [{pointer}]", pointer = in(reg) &pointer, options(readonly, nostack, preserves_flags));
    }

    let (_, _, _, basic) = cpuid(1, 0);
    let (_, structured, structured_more, _) = cpuid(7, 0);
    let (_, _, _, extended) = cpuid(0x8000_0001, 0);
    require(basic & (1 << 24) != 0 && basic & (1 << 26) != 0, "FXSR and SSE2");
    require(extended & (1 << 20) != 0, "the no-execute bit");
    require(extended & (1 << 11) != 0, "the syscall instruction");
    require(structured & (1 << 7) != 0, "SMEP");
    require(structured & (1 << 20) != 0, "SMAP");

    // SAFETY: as above; control registers gain protections only.
    unsafe {
        // No-execute pages and `syscall`.
        wrmsr(0xC000_0080, rdmsr(0xC000_0080) | 1 << 11 | 1);
        // Write protection in the kernel, native FPU errors, FPU present and not emulated.
        asm!("mov rax, cr0", "or rax, {set}", "and rax, {clear}", "mov cr0, rax",
            set = in(reg) (1u64 << 16 | 1 << 5 | 1 << 1), clear = in(reg) !(1u64 << 2 | 1 << 3),
            out("rax") _, options(nomem, nostack));
        // Machine checks as an exception, which is a panic (FS-49): without this bit the
        // processor shuts down on one, and nothing is said. FXSAVE and SSE exceptions, SMEP,
        // SMAP.
        // And, where the processor has it, no reading of where the kernel's tables are from
        // a unit (`sgdt`, `sidt`): they would give it addresses of the kernel (FS-54).
        let hides_tables = if structured_more & (1 << 2) != 0 { 1u64 << 11 } else { 0 };
        asm!("mov rax, cr4", "or rax, {set}", "mov cr4, rax",
            set = in(reg) (1u64 << 6 | 1 << 9 | 1 << 10 | 1 << 20 | 1 << 21 | hides_tables),
            out("rax") _, options(nomem, nostack));
        asm!("fninit", options(nomem, nostack));

        // `syscall` enters at syscall_entry with the kernel's segments and with interrupts,
        // single-stepping, direction, alignment check, nested task and I/O privilege off.
        wrmsr(0xC000_0081, KERNEL_CODE << 32 | 0x10 << 48);
        wrmsr(0xC000_0082, syscall_entry as *const () as u64);
        wrmsr(0xC000_0084, 0x0004_7700);
    }

    // The two interrupt controllers: vectors 32 to 47, every line closed until the timer starts.
    // Each takes an interrupt as ended when it is delivered: the kernel takes none while it
    // handles one, so it need not say when it is done, which would be a write to a port on
    // every tick of the timer, at the cost of the unit running (FS-33).
    for (port, vector, wiring) in [(0x20u16, 32u8, 4u8), (0xA0, 40, 2)] {
        outb(port, 0x11);
        outb(port + 1, vector);
        outb(port + 1, wiring);
        outb(port + 1, 0x03);
    }
    outb(0x21, 0xFF);
    outb(0xA1, 0xFF);
}

/// The processor's clock: the cycles its time-stamp counter has counted. It goes on at one
/// rate whatever runs, so it measures what a unit used to the cycle, where the timer only
/// says that about a millisecond has passed (FS-33).
pub fn clock() -> u64 {
    let (low, high): (u32, u32);
    // SAFETY: `rdtsc` reads a counter into the two registers and has no other effect.
    unsafe { asm!("rdtsc", out("eax") low, out("edx") high, options(nomem, nostack, preserves_flags)) };
    (high as u64) << 32 | low as u64
}

/// The timer's input: its channels count down at this rate, in pulses a second.
const TIMER_HERTZ: u64 = 1_193_182;

static CYCLES_PER_SECOND: Single<Cell<u64>> = Single::new(Cell::new(0));

/// How many cycles the processor's clock counts in a second, as `calibrate_clock` found.
pub fn cycles_per_second() -> u64 {
    CYCLES_PER_SECOND.get()
}

/// The clock and the count of the timer's channel 2 at one moment, and how many cycles
/// taking them took: the moment is known no better than to half of that.
fn clock_and_count() -> (u64, u64, u64) {
    let before = clock();
    // The count as it is now is held for the two reads that follow, low byte first.
    outb(0x43, 0x80);
    let took = clock() - before;
    let count = inb(0x42) as u64 | (inb(0x42) as u64) << 8;
    (before + took / 2, count, took)
}

/// One measurement of the clock's rate against the timer's channel 2, which interrupts
/// nothing, over 10 ms, in cycles a second. None when it cannot be relied on: the machine
/// under this one was away while either end was taken, or for so long that the count ran out.
fn measure_clock() -> Option<u64> {
    const PULSES: u64 = TIMER_HERTZ / 100;
    // The channel's gate open and the speaker off; then the mode that counts down once, from
    // the most a channel counts, and raises its output when it is done.
    outb(0x61, inb(0x61) & !0x02 | 0x01);
    outb(0x43, 0xB0);
    outb(0x42, 0xFF);
    outb(0x42, 0xFF);
    let (start, from, took_first) = clock_and_count();
    let (mut end, mut to, mut took_last) = (start, from, 0);
    while to <= from && from - to < PULSES {
        (end, to, took_last) = clock_and_count();
    }
    // The output is up: the count ran out and began again, once or more, and says nothing.
    let ran_out = inb(0x61) & 0x20 != 0 || to >= from;
    // Both ends known to a thousandth of the interval, together.
    let sharp = (took_first + took_last) * 500 < end - start;
    (!ran_out && sharp).then(|| (end - start) * TIMER_HERTZ / (from - to))
}

/// The rate of the clock by the timer: the lowest of eight measurements that two others
/// confirm to a thousandth. None when no three agree.
fn measured_rate() -> Option<u64> {
    let mut rates = [0u64; 8];
    let mut count = 0;
    for _ in 0..24 {
        if count == rates.len() {
            break;
        }
        if let Some(rate) = measure_clock() {
            rates[count] = rate;
            count += 1;
        }
    }
    let rates = &mut rates[..count];
    rates.sort_unstable();
    rates.windows(3).find(|three| three[2] - three[0] <= three[0] / 1000).map(|three| three[0])
}

#[repr(C, align(64))]
struct InOnePage<T>(UnsafeCell<T>);

/// Where a machine under this one writes what it knows of the clock, when asked.
static MACHINE_CLOCK: Single<InOnePage<[u8; 32]>> = Single::new(InOnePage(UnsafeCell::new([0; 32])));

/// The rate of the clock as the machine itself states it, in cycles a second, where it does:
/// the processor, by the rate of its crystal and the clock's ratio to it; or the machine
/// under this one, in a leaf of its own or, if it is KVM, in the page it keeps for a guest's
/// clock. A constant of the machine, where the timer is a second clock that can be set
/// wrong, slowed or interrupted.
fn stated_rate() -> Option<u64> {
    let (most, ..) = cpuid(0, 0);
    if most >= 0x15 {
        let (denominator, numerator, crystal, _) = cpuid(0x15, 0);
        if denominator != 0 && numerator != 0 && crystal != 0 {
            return Some(crystal as u64 * numerator as u64 / denominator as u64);
        }
    }
    // Leaf 1 says whether a machine is under this one; its leaves start at 0x4000_0000.
    if cpuid(1, 0).2 & (1 << 31) == 0 {
        return None;
    }
    let (most, b, c, d) = cpuid(0x4000_0000, 0);
    if most >= 0x4000_0010 {
        let (kilohertz, ..) = cpuid(0x4000_0010, 0);
        if kilohertz != 0 {
            return Some(kilohertz as u64 * 1000);
        }
    }
    // "KVMKVMKVM", and the feature of a clock page asked for through its second register.
    if (b, c, d) != (0x4B4D_564B, 0x564B_4D56, 0x4D) || cpuid(0x4000_0001, 0).0 & (1 << 3) == 0 {
        return None;
    }
    let page = MACHINE_CLOCK.0.0.get();
    // SAFETY: KVM said it has this register. It takes the physical address of 32 bytes that
    // do not cross a page, which the static is (aligned to 64, in the image, whose physical
    // address is its own less `KERNEL_BASE`), and fills them before this processor goes on;
    // writing 0 ends that, so nothing writes there after the read.
    let (multiplier, shift) = unsafe {
        wrmsr(0x4B56_4D01, (page as u64 - KERNEL_BASE) | 1);
        let bytes = page.read_volatile();
        wrmsr(0x4B56_4D01, 0);
        (u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]), bytes[28] as i8)
    };
    if multiplier == 0 || !(-31..=31).contains(&shift) {
        return None;
    }
    // A nanosecond count is the cycles shifted by `shift`, times the multiplier, over 2^32.
    let rate = (1_000_000_000u128 << 32) / u128::from(multiplier);
    Some(if shift >= 0 { rate >> shift } else { rate << -shift } as u64)
}

/// Finds the rate of the processor's clock, once, at boot, and says on the serial port what
/// it took and why. What the machine states is taken, when the timer does not contradict it
/// by more than a tenth: the timer's own rate is known no better than the clock that drives
/// it, and under another machine that one is corrected as it goes. Without such a word the
/// timer's measure is taken; and a rate that nothing confirms is said to be one.
pub fn calibrate_clock() {
    let (stated, measured) = (stated_rate(), measured_rate());
    let kilohertz = |rate: u64| rate / 1000;
    let rate = match (stated, measured) {
        (Some(stated), Some(measured)) if stated.abs_diff(measured) <= stated / 10 => {
            crate::println!("processor clock: {} kHz, stated; {} kHz by the timer", kilohertz(stated), kilohertz(measured));
            stated
        }
        (Some(stated), Some(measured)) => {
            crate::println!(
                "dromos: the processor's clock is NOT TO BE TRUSTED: stated {} kHz, {} kHz by the timer, which is taken",
                kilohertz(stated), kilohertz(measured)
            );
            measured
        }
        (Some(stated), None) => {
            crate::println!("processor clock: {} kHz, stated; the timer's measurements do not agree", kilohertz(stated));
            stated
        }
        (None, Some(measured)) => {
            crate::println!("processor clock: {} kHz by the timer; the machine states none", kilohertz(measured));
            measured
        }
        (None, None) => {
            // Something to go on with: one measurement, whatever it is worth.
            let rate = (0..100).find_map(|_| measure_clock()).unwrap_or(TIMER_HERTZ * 1000);
            crate::println!(
                "dromos: the processor's clock is NOT TO BE TRUSTED: the machine states no rate and the timer's \
                 measurements do not agree; {} kHz is taken",
                kilohertz(rate)
            );
            rate
        }
    };
    CYCLES_PER_SECOND.set(rate.max(1));
}

/// Starts the timer: channel 0, a square wave every millisecond, and its line opened. Called
/// last before the first unit runs: a tick that comes while interrupts are off waits, and a
/// machine that makes up for ticks not taken delivers them faster than they are due, so a
/// timer started before the kernel's set-up would count the first unit time it did not run.
pub fn start_timer() {
    let divisor = 1_193_182u32 / 1000;
    outb(0x43, 0x36);
    outb(0x40, divisor as u8);
    outb(0x40, (divisor >> 8) as u8);
    outb(0x21, 0xFE);
}

/// What an entry pushes, lowest address first: `entry.s`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Frame {
    r15: u64,
    r14: u64,
    r13: u64,
    r12: u64,
    r11: u64,
    r10: u64,
    r9: u64,
    r8: u64,
    rbp: u64,
    rdi: u64,
    rsi: u64,
    rdx: u64,
    rcx: u64,
    rbx: u64,
    rax: u64,
    vector: u64,
    error: u64,
    rip: u64,
    cs: u64,
    rflags: u64,
    rsp: u64,
    ss: u64,
}

/// A thread's registers while it does not run: the frame, and after it the four segment
/// registers a unit can load, which no entry saves by itself (FS-54). Only this module can
/// set where it runs and with which privileges: it always leaves for ring 3 with interrupts
/// on.
#[repr(C)]
pub struct Context(Cell<Frame>, Cell<[u16; 4]>);

impl Context {
    /// A thread about to enter `entry` with `argument` in its first register and a stack laid
    /// out as after a call. None when either address is not a unit's.
    pub fn new(entry: u64, stack_top: u64, argument: u64) -> Option<Context> {
        if entry >= USER_END || stack_top > USER_END || stack_top < USER_START {
            return None;
        }
        let mut frame = Frame {
            r15: 0, r14: 0, r13: 0, r12: 0, r11: 0, r10: 0, r9: 0, r8: 0, rbp: 0,
            rdi: argument, rsi: 0, rdx: 0, rcx: 0, rbx: 0, rax: 0, vector: 0, error: 0,
            rip: entry, cs: 0, rflags: 0, rsp: (stack_top & !15) - 8, ss: 0,
        };
        sanitise(&mut frame);
        Some(Context(Cell::new(frame), Cell::new([0; 4])))
    }

    fn save(&self, frame: &Frame) {
        let mut frame = *frame;
        sanitise(&mut frame);
        self.0.set(frame);
        let (ds, es, fs, gs): (u16, u16, u16, u16);
        // SAFETY: reads four segment registers; nothing changes. They hold what the thread
        // that entered left in them: the kernel loads none of them after boot but in
        // `restore_segments`.
        unsafe {
            asm!("mov {ds:x}, ds", "mov {es:x}, es", "mov {fs:x}, fs", "mov {gs:x}, gs",
                ds = out(reg) ds, es = out(reg) es, fs = out(reg) fs, gs = out(reg) gs,
                options(nomem, nostack, preserves_flags));
        }
        self.1.set([ds, es, fs, gs]);
    }

    /// Puts the thread's own segment registers back before it runs, so that none holds what
    /// another thread loaded (FS-54).
    fn restore_segments(&self) {
        let [ds, es, fs, gs] = self.1.get();
        // SAFETY: each value was read from the register it goes back to, so the processor
        // took it once, and the descriptor tables have not changed since; in 64-bit mode
        // the kernel uses none of the four.
        unsafe {
            asm!("mov ds, {ds:x}", "mov es, {es:x}", "mov fs, {fs:x}", "mov gs, {gs:x}",
                ds = in(reg) ds, es = in(reg) es, fs = in(reg) fs, gs = in(reg) gs,
                options(nomem, nostack, preserves_flags));
        }
    }

    /// The thread makes its system call again when it next runs: it goes back to the
    /// `syscall` instruction, two bytes long, with every register as it entered. This is how
    /// a call that was interrupted between two steps goes on (FS-56).
    pub fn again(&self) {
        let mut frame = self.0.get();
        frame.rip = frame.rip.wrapping_sub(2);
        self.0.set(frame);
    }

    /// The system call's number and its arguments.
    pub fn number(&self) -> u64 {
        self.0.get().rax
    }

    pub fn arguments(&self) -> [u64; 3] {
        let frame = self.0.get();
        [frame.rdi, frame.rsi, frame.rdx]
    }

    /// What the system call returns: a status and a value (abi).
    pub fn set_result(&self, status: u64, value: u64) {
        let mut frame = self.0.get();
        frame.rax = status;
        frame.rdx = value;
        self.0.set(frame);
    }
}

/// Whatever a frame held, the thread leaves for ring 3, interrupts on, no I/O privilege.
fn sanitise(frame: &mut Frame) {
    frame.cs = USER_CODE;
    frame.ss = USER_DATA;
    frame.rflags = frame.rflags & FLAGS_OF_A_UNIT | FLAG_INTERRUPTS | 2;
}

/// A thread's vector registers while another thread's are in the processor (FS-54).
#[repr(C, align(16))]
pub struct Fpu(UnsafeCell<[u8; 512]>);

impl Fpu {
    /// The state a thread starts with: every register zero, every exception masked.
    pub fn new() -> Fpu {
        let mut image = [0u8; 512];
        image[0..2].copy_from_slice(&0x037Fu16.to_le_bytes());
        image[24..28].copy_from_slice(&0x1F80u32.to_le_bytes());
        Fpu(UnsafeCell::new(image))
    }

    pub fn save(&self) {
        // SAFETY: the area is 512 bytes aligned to 16, as `fxsave64` needs, and no reference
        // to its contents exists outside these two functions.
        unsafe { asm!("fxsave64 [{area}]", area = in(reg) self.0.get(), options(nostack, preserves_flags)) };
    }

    pub fn restore(&self) {
        // SAFETY: as `save`; the area holds either `new`'s image or what `save` wrote, so
        // its reserved bits are valid.
        unsafe { asm!("fxrstor64 [{area}]", area = in(reg) self.0.get(), options(nostack, preserves_flags)) };
    }
}

/// Why a unit's thread entered the kernel.
pub enum Trap {
    SystemCall,
    Timer,
    /// An interrupt the kernel has no use for.
    Other,
    /// A kind of `abi::fault`, and its address.
    Fault(u64, u64),
}

fn fault_address() -> u64 {
    let address: u64;
    // SAFETY: reading CR2 has no effect.
    unsafe { asm!("mov {}, cr2", out(reg) address, options(nomem, nostack, preserves_flags)) };
    address
}

/// Whether the number is an address the processor accepts (canonical): its upper 17 bits
/// are all equal.
fn is_address(number: u64) -> bool {
    !(0x0000_8000_0000_0000..0xFFFF_8000_0000_0000).contains(&number)
}

/// The seam `abi::seam::TICK_BEFORE_FETCH_FAULT`: whether this page fault, from a unit, is
/// one on fetching an instruction at or above `USER_END` by a unit the seam is armed for.
/// The seam is then spent.
#[cfg(feature = "test-seams")]
fn tick_before(frame: &Frame) -> bool {
    frame.rip >= USER_END && fault_address() == frame.rip && crate::sched::take_seam_tick()
}

#[cfg(not(feature = "test-seams"))]
fn tick_before(_: &Frame) -> bool {
    false
}

/// Whether any entry since this was last asked found the alignment-check flag set once
/// `entry.s` had cleared it: the seam `abi::seam::ALIGNMENT_CHECK`. With the flag set the
/// kernel could touch a unit's memory (FS-53); a unit can set it, and only a system call's
/// entry clears it by itself.
#[cfg(feature = "test-seams")]
static FLAG_SEEN: Single<Cell<bool>> = Single::new(Cell::new(false));

#[cfg(feature = "test-seams")]
pub fn take_flag_seen() -> bool {
    FLAG_SEEN.replace(false)
}

#[cfg(feature = "test-seams")]
fn note_flag() {
    let flags: u64;
    // SAFETY: pushes the flags and pops them into a register; nothing else changes.
    unsafe { asm!("pushfq", "pop {}", out(reg) flags, options(nomem, preserves_flags)) };
    if flags & (1 << 18) != 0 {
        FLAG_SEEN.set(true);
    }
}

/// Every entry arrives here, from `entry.s`, which has cleared the alignment-check flag: no
/// unit lifts SMAP for the kernel (FS-53).
// SAFETY: the name is the one `entry.s` calls, and no other symbol of the kernel has it.
#[unsafe(no_mangle)]
extern "C" fn trap_entry(frame: &mut Frame) {
    #[cfg(feature = "test-seams")]
    note_flag();
    // A non-maskable interrupt or a machine check is the machine's failure, whatever was
    // running: never a unit's fault (FS-49).
    if frame.vector == 2 || frame.vector == 18 {
        panic!("the machine failed: vector {} at {:#x}", frame.vector, frame.rip);
    }
    if frame.cs & 3 == 0 {
        // From the kernel itself: only an interrupt while idling, or let in between two
        // steps of long work, is expected, and the timer's does no more than say it came.
        if (32..48).contains(&frame.vector) {
            if frame.vector == 32 {
                TICKED.set(true);
            }
            return;
        }
        panic!(
            "fault {} in the kernel at {:#x}, error {:#x}, address {:#x}",
            frame.vector, frame.rip, frame.error, fault_address()
        );
    }
    let trap = match frame.vector {
        // The seam: the fault is taken as the timer's interrupt arriving where the unit is,
        // and goes the timer's way from here on. No interrupt is in service, so none is
        // ended. The unit is resumed where it was, and its fetch faults again.
        14 if tick_before(frame) => Trap::Timer,
        256 => Trap::SystemCall,
        32 => Trap::Timer,
        33..48 => Trap::Other,
        14 => Trap::Fault(abi::fault::MEMORY, fault_address()),
        0 => Trap::Fault(abi::fault::DIVIDE, frame.rip),
        _ => Trap::Fault(abi::fault::INSTRUCTION, frame.rip),
    };
    // A number that is no address cannot be returned to: `iretq` itself would fault, in the
    // kernel. Any address can, the kernel's too: a unit that jumped there and was interrupted
    // before the processor fetched from it is resumed like any other, and then faults with
    // the kind and address of that access (FS-16), not with those of the interrupt.
    let trap = match trap {
        Trap::Fault(..) => trap,
        _ if !is_address(frame.rip) => Trap::Fault(abi::fault::INSTRUCTION, frame.rip),
        _ => trap,
    };
    crate::sched::from_unit(|context| context.save(frame), trap);
    leave()
}

/// Leaves the kernel for the thread the scheduler picks. Does not return.
pub fn leave() -> ! {
    let context = crate::sched::pick();
    // SAFETY: `pick` returns the context of the thread the scheduler holds as current, which
    // stays alive until the next entry; its frame was sanitised by `Context`, so `iretq`
    // goes to ring 3 at a canonical address, and the frame is the context's first field.
    // Every value of the kernel's has been dropped: `pick` returns a plain pointer.
    unsafe {
        (*context).restore_segments();
        resume(context.cast::<Frame>())
    }
}

/// What the boot loader handed over, when `start_info` is where it says it is.
pub fn boot_info(start_info: u64) -> Option<pvh::StartInfo> {
    // SAFETY: the address is the one the loader passed in %ebx, below 4 GiB; the first GiB
    // is readable at the direct map from `boot.s` on, and `read` checks the address lies in
    // it and starts with PVH magic number.
    unsafe { pvh::StartInfo::read(start_info, BOOT_MAPPED) }
}
