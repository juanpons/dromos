//! BS-54: a register carries nothing across.
//!
//! `a` and `b` each run 100,000 rounds. A round loads every register the unit can use with
//! the unit's pattern, a byte repeated: the general registers but `rsp`, the 16 SSE registers,
//! and the 8 MMX registers where a unit can use them. The four segment registers a unit can
//! load take a value of the unit's own, and so do the flags a unit may set. Then it either makes a system call or
//! spins, in a loop that uses no register, for more than a tick, so that the timer takes the
//! processor from it and the other unit has a turn. Then every register is stored and looked at.
//!
//! The system calls, in turn: `yield`; `stamp`; a `derive` of a handle that names nothing; a
//! number above the last; `read-unit`; a `call` that another unit answers, so that the thread
//! waits in the kernel and is resumed by that unit's reply; and a `derive` that returns a
//! handle. Registers that carry an argument hold the argument, the others the pattern.
//!
//! Meanwhile `t` makes units that load every register with a third pattern and fault, one
//! after another: `a` and `b` are resumed after another unit's fault as well.
//!
//! After a round:
//! - `rsp` is what it was;
//! - after a spin every other register holds what was loaded; every other spin counts in
//!   `rcx` and changes no flag, and after it the flags are what was loaded;
//! - the segment registers hold what was loaded, after a spin and after a system call, and
//!   after a system call the flags do too;
//! - after a system call `rax` holds the status the call is to return and `rdx` its value;
//!   `rcx` and `r11` are lost, as the ABI says; every other register holds what was loaded;
//! - no register, those four included, holds an address in the kernel's half, or another
//!   unit's pattern, in either half of its 64 bits.
//!
//! AVX is not enabled for a unit (ARCHITECTURE.md, "Security"): a unit that executes an AVX
//! instruction must fault, else there are registers this test does not load.

use core::arch::global_asm;
use core::sync::atomic::Ordering::Relaxed;
use dromos_test_units::{
    Outcome, PAGE_RIGHTS, PENDING, Page, ROLE_PAGE, T, facts_of, fail, need, slot, status_name,
};
use unit::abi::{Call, ITSELF, Message, NO_HANDLE, Pass, Refusal, Stamp, UnitFacts, call, fault, right};
use unit::{drop_capability, end, println};

use crate::{FAULT_SEEN, Make, QUOTA, Shared, UPPER_START, calibrate, fault_message, idle, images, make, rdtsc, role, served};

/// How many rounds each unit makes. Fixed by the scenario.
const ROUNDS: u64 = 100_000;
/// One round in so many is a spin.
const SPIN_EVERY: u64 = 50;
/// How long a spin lasts, in microseconds: more than a tick of 1 ms.
const SPIN_MICROSECONDS: u64 = 1_300;
/// The patterns: `a`'s, `b`'s, and that of the units that fault. Fixed by the scenario.
const PATTERNS: [u64; 3] = [0xA1, 0xB2, 0xC3];
/// The least of a unit's rounds that another unit's fault, and the other unit's turn, fell into.
const LEAST_AROUND: u64 = 100;

/// What each loads into `ds`, `es`, `fs` and `gs`. A unit may load two selectors there: the
/// one of its own data, which its stack has, and one that names no segment, whose privilege
/// bits the processor does not keep across a return to the unit. So `a` loads its data's
/// selector, as the units that fault do, and `b` the one that names none.
fn segments(which: usize) -> u64 {
    let stack: u64;
    // SAFETY: reads the stack's selector, and nothing else.
    unsafe { core::arch::asm!("xor {0:e}, {0:e}", "mov {0:x}, ss", out(reg) stack, options(nomem, nostack)) };
    if which == 0 { stack } else { 0 }
}
/// The flags that are a unit's to set and to keep: carry, parity, adjust, zero, sign,
/// direction and overflow. `a` sets carry, adjust, sign and overflow, `b` the three others.
/// Two more a unit can set, identification and alignment check, which say nothing of its
/// work: `a` loads the one and `b` the other, and what becomes of them is written out, not judged.
const FLAGS_SETTABLE: u64 = 0xCD5;
const FLAGS: [u64; 2] = [0x891, 0x444];
const FLAGS_MORE: [u64; 2] = [0x20_0000, 0x04_0000];
/// Set in what is loaded, as the processor has them: the bit that is always set, and interrupts on.
const FLAGS_ALWAYS: u64 = 0x202;

const fn repeated(byte: u64) -> u64 {
    byte * 0x0101_0101_0101_0101
}

/// The registers, in the order they are stored.
const NAMES: [&str; 16] =
    ["rax", "rbx", "rcx", "rdx", "rsi", "rdi", "rbp", "rsp", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15"];
const RAX: usize = 0;
const RCX: usize = 2;
const RDX: usize = 3;
const RSP: usize = 7;
const R11: usize = 11;

/// What a round works with. The code below names each by its symbol.
#[repr(C, align(16))]
struct Round {
    /// 0: the pattern, twice, for the SSE and MMX registers.
    pattern: [u64; 2],
    /// 16: what is loaded into each general register, in the order of `NAMES`; `rsp`'s is not used.
    load: [u64; 16],
    /// 144: not 0 for a spin, and how many times the spin's loop turns.
    spin: u64,
    turns: u64,
    /// 160: not 0 when the unit can use the MMX registers.
    mmx: u64,
    /// 168: the stack pointer before the round.
    stack: u64,
    /// 176: every general register after the round.
    after: [u64; 16],
    /// 304: the SSE registers after the round, 16 bytes each; then the MMX registers.
    sse: [[u64; 2]; 16],
    mm: [u64; 8],
    /// 624: what is loaded into `ds`, `es`, `fs` and `gs`, and at 656 into the flags.
    segments: [u64; 4],
    flags: u64,
    /// 664: the four segment registers after the round, and at 696 the flags.
    segments_after: [u64; 4],
    flags_after: u64,
    /// 704: the flags before the round, put back when it is over.
    flags_were: u64,
    /// 712: where the round goes once every register is loaded: the system call, the spin,
    /// or the spin that keeps the flags.
    path: u64,
}

#[unsafe(no_mangle)]
static HOSTILE_ROUND: Shared<Round> = Shared::new(Round {
    pattern: [0; 2],
    load: [0; 16],
    spin: 0,
    turns: 0,
    mmx: 0,
    stack: 0,
    after: [0; 16],
    sse: [[0; 2]; 16],
    mm: [0; 8],
    segments: [0; 4],
    flags: 0,
    segments_after: [0; 4],
    flags_after: 0,
    flags_were: 0,
    path: 0,
});

const _: () = assert!(
    core::mem::offset_of!(Round, load) == 16
        && core::mem::offset_of!(Round, spin) == 144
        && core::mem::offset_of!(Round, turns) == 152
        && core::mem::offset_of!(Round, mmx) == 160
        && core::mem::offset_of!(Round, stack) == 168
        && core::mem::offset_of!(Round, after) == 176
        && core::mem::offset_of!(Round, sse) == 304
        && core::mem::offset_of!(Round, mm) == 560
        && core::mem::offset_of!(Round, segments) == 624
        && core::mem::offset_of!(Round, flags) == 656
        && core::mem::offset_of!(Round, segments_after) == 664
        && core::mem::offset_of!(Round, flags_after) == 696
        && core::mem::offset_of!(Round, flags_were) == 704
        && core::mem::offset_of!(Round, path) == 712
);

global_asm!(
    ".global hostile_round",
    "hostile_round:",
    "    push rbx",
    "    push rbp",
    "    push r12",
    "    push r13",
    "    push r14",
    "    push r15",
    "    mov [rip + HOSTILE_ROUND + 168], rsp",
    "    pushfq",
    "    pop qword ptr [rip + HOSTILE_ROUND + 704]",
    "    movdqu xmm0, [rip + HOSTILE_ROUND]",
    "    movdqu xmm1, [rip + HOSTILE_ROUND]",
    "    movdqu xmm2, [rip + HOSTILE_ROUND]",
    "    movdqu xmm3, [rip + HOSTILE_ROUND]",
    "    movdqu xmm4, [rip + HOSTILE_ROUND]",
    "    movdqu xmm5, [rip + HOSTILE_ROUND]",
    "    movdqu xmm6, [rip + HOSTILE_ROUND]",
    "    movdqu xmm7, [rip + HOSTILE_ROUND]",
    "    movdqu xmm8, [rip + HOSTILE_ROUND]",
    "    movdqu xmm9, [rip + HOSTILE_ROUND]",
    "    movdqu xmm10, [rip + HOSTILE_ROUND]",
    "    movdqu xmm11, [rip + HOSTILE_ROUND]",
    "    movdqu xmm12, [rip + HOSTILE_ROUND]",
    "    movdqu xmm13, [rip + HOSTILE_ROUND]",
    "    movdqu xmm14, [rip + HOSTILE_ROUND]",
    "    movdqu xmm15, [rip + HOSTILE_ROUND]",
    "    cmp qword ptr [rip + HOSTILE_ROUND + 160], 0",
    "    je 2f",
    "    movq mm0, [rip + HOSTILE_ROUND]",
    "    movq mm1, [rip + HOSTILE_ROUND]",
    "    movq mm2, [rip + HOSTILE_ROUND]",
    "    movq mm3, [rip + HOSTILE_ROUND]",
    "    movq mm4, [rip + HOSTILE_ROUND]",
    "    movq mm5, [rip + HOSTILE_ROUND]",
    "    movq mm6, [rip + HOSTILE_ROUND]",
    "    movq mm7, [rip + HOSTILE_ROUND]",
    "2:  mov eax, [rip + HOSTILE_ROUND + 624]",
    "    mov ds, ax",
    "    mov eax, [rip + HOSTILE_ROUND + 632]",
    "    mov es, ax",
    "    mov eax, [rip + HOSTILE_ROUND + 640]",
    "    mov fs, ax",
    "    mov eax, [rip + HOSTILE_ROUND + 648]",
    "    mov gs, ax",
    // The flags last of what changes them: a `mov` leaves them as they are.
    "    push qword ptr [rip + HOSTILE_ROUND + 656]",
    "    popfq",
    "    mov rax, [rip + HOSTILE_ROUND + 16]",
    "    mov rbx, [rip + HOSTILE_ROUND + 24]",
    "    mov rcx, [rip + HOSTILE_ROUND + 32]",
    "    mov rdx, [rip + HOSTILE_ROUND + 40]",
    "    mov rsi, [rip + HOSTILE_ROUND + 48]",
    "    mov rdi, [rip + HOSTILE_ROUND + 56]",
    "    mov rbp, [rip + HOSTILE_ROUND + 64]",
    "    mov r8, [rip + HOSTILE_ROUND + 80]",
    "    mov r9, [rip + HOSTILE_ROUND + 88]",
    "    mov r10, [rip + HOSTILE_ROUND + 96]",
    "    mov r11, [rip + HOSTILE_ROUND + 104]",
    "    mov r12, [rip + HOSTILE_ROUND + 112]",
    "    mov r13, [rip + HOSTILE_ROUND + 120]",
    "    mov r14, [rip + HOSTILE_ROUND + 128]",
    "    mov r15, [rip + HOSTILE_ROUND + 136]",
    "    jmp qword ptr [rip + HOSTILE_ROUND + 712]",
    ".global hostile_round_call",
    "hostile_round_call:",
    "    syscall",
    "    jmp 4f",
    // A spin that uses no register, and changes the flags.
    ".global hostile_round_spin",
    "hostile_round_spin:",
    "3:  sub qword ptr [rip + HOSTILE_ROUND + 152], 1",
    "    jnz 3b",
    "    jmp 4f",
    // A spin that changes no flag, and uses `rcx` to count.
    ".global hostile_round_keep",
    "hostile_round_keep:",
    "    mov rcx, [rip + HOSTILE_ROUND + 152]",
    "6:  lea rcx, [rcx - 1]",
    "    jrcxz 4f",
    "    jmp 6b",
    "4:  pushfq",
    "    pop qword ptr [rip + HOSTILE_ROUND + 696]",
    "    mov [rip + HOSTILE_ROUND + 176], rax",
    "    mov [rip + HOSTILE_ROUND + 184], rbx",
    "    mov [rip + HOSTILE_ROUND + 192], rcx",
    "    mov [rip + HOSTILE_ROUND + 200], rdx",
    "    mov [rip + HOSTILE_ROUND + 208], rsi",
    "    mov [rip + HOSTILE_ROUND + 216], rdi",
    "    mov [rip + HOSTILE_ROUND + 224], rbp",
    "    mov [rip + HOSTILE_ROUND + 232], rsp",
    "    mov [rip + HOSTILE_ROUND + 240], r8",
    "    mov [rip + HOSTILE_ROUND + 248], r9",
    "    mov [rip + HOSTILE_ROUND + 256], r10",
    "    mov [rip + HOSTILE_ROUND + 264], r11",
    "    mov [rip + HOSTILE_ROUND + 272], r12",
    "    mov [rip + HOSTILE_ROUND + 280], r13",
    "    mov [rip + HOSTILE_ROUND + 288], r14",
    "    mov [rip + HOSTILE_ROUND + 296], r15",
    "    xor eax, eax",
    "    mov ax, ds",
    "    mov [rip + HOSTILE_ROUND + 664], rax",
    "    mov ax, es",
    "    mov [rip + HOSTILE_ROUND + 672], rax",
    "    mov ax, fs",
    "    mov [rip + HOSTILE_ROUND + 680], rax",
    "    mov ax, gs",
    "    mov [rip + HOSTILE_ROUND + 688], rax",
    "    movdqu [rip + HOSTILE_ROUND + 304], xmm0",
    "    movdqu [rip + HOSTILE_ROUND + 320], xmm1",
    "    movdqu [rip + HOSTILE_ROUND + 336], xmm2",
    "    movdqu [rip + HOSTILE_ROUND + 352], xmm3",
    "    movdqu [rip + HOSTILE_ROUND + 368], xmm4",
    "    movdqu [rip + HOSTILE_ROUND + 384], xmm5",
    "    movdqu [rip + HOSTILE_ROUND + 400], xmm6",
    "    movdqu [rip + HOSTILE_ROUND + 416], xmm7",
    "    movdqu [rip + HOSTILE_ROUND + 432], xmm8",
    "    movdqu [rip + HOSTILE_ROUND + 448], xmm9",
    "    movdqu [rip + HOSTILE_ROUND + 464], xmm10",
    "    movdqu [rip + HOSTILE_ROUND + 480], xmm11",
    "    movdqu [rip + HOSTILE_ROUND + 496], xmm12",
    "    movdqu [rip + HOSTILE_ROUND + 512], xmm13",
    "    movdqu [rip + HOSTILE_ROUND + 528], xmm14",
    "    movdqu [rip + HOSTILE_ROUND + 544], xmm15",
    "    cmp qword ptr [rip + HOSTILE_ROUND + 160], 0",
    "    je 5f",
    "    movq [rip + HOSTILE_ROUND + 560], mm0",
    "    movq [rip + HOSTILE_ROUND + 568], mm1",
    "    movq [rip + HOSTILE_ROUND + 576], mm2",
    "    movq [rip + HOSTILE_ROUND + 584], mm3",
    "    movq [rip + HOSTILE_ROUND + 592], mm4",
    "    movq [rip + HOSTILE_ROUND + 600], mm5",
    "    movq [rip + HOSTILE_ROUND + 608], mm6",
    "    movq [rip + HOSTILE_ROUND + 616], mm7",
    "    emms",
    "5:  mov rsp, [rip + HOSTILE_ROUND + 168]",
    "    push qword ptr [rip + HOSTILE_ROUND + 704]",
    "    popfq",
    "    pop r15",
    "    pop r14",
    "    pop r13",
    "    pop r12",
    "    pop rbp",
    "    pop rbx",
    "    ret",
    // A unit that loads every register with a pattern and faults. `rdi`: the pattern; `rsi`:
    // the kind of fault, or 4 for an AVX instruction and 5 for an MMX one, which are to say
    // whether the unit can use those registers: it returns if the instruction did not fault.
    ".global hostile_filled_fault",
    "hostile_filled_fault:",
    "    cmp rsi, 4",
    "    je 6f",
    "    cmp rsi, 5",
    "    je 7f",
    "    xor eax, eax", // the segment registers of a unit that faults: its data's selector
    "    mov ax, ss",
    "    mov ds, ax",
    "    mov es, ax",
    "    mov fs, ax",
    "    mov gs, ax",
    "    mov [rip + HOSTILE_ROUND], rdi",
    "    mov [rip + HOSTILE_ROUND + 8], rdi",
    "    mov [rip + HOSTILE_ROUND + 16], rsi",
    "    movdqu xmm0, [rip + HOSTILE_ROUND]",
    "    movdqu xmm1, [rip + HOSTILE_ROUND]",
    "    movdqu xmm2, [rip + HOSTILE_ROUND]",
    "    movdqu xmm3, [rip + HOSTILE_ROUND]",
    "    movdqu xmm4, [rip + HOSTILE_ROUND]",
    "    movdqu xmm5, [rip + HOSTILE_ROUND]",
    "    movdqu xmm6, [rip + HOSTILE_ROUND]",
    "    movdqu xmm7, [rip + HOSTILE_ROUND]",
    "    movdqu xmm8, [rip + HOSTILE_ROUND]",
    "    movdqu xmm9, [rip + HOSTILE_ROUND]",
    "    movdqu xmm10, [rip + HOSTILE_ROUND]",
    "    movdqu xmm11, [rip + HOSTILE_ROUND]",
    "    movdqu xmm12, [rip + HOSTILE_ROUND]",
    "    movdqu xmm13, [rip + HOSTILE_ROUND]",
    "    movdqu xmm14, [rip + HOSTILE_ROUND]",
    "    movdqu xmm15, [rip + HOSTILE_ROUND]",
    "    mov rax, rdi",
    "    mov rbx, rdi",
    "    mov rcx, rdi",
    "    mov rdx, rdi",
    "    mov rsi, rdi",
    "    mov rbp, rdi",
    "    mov r8, rdi",
    "    mov r9, rdi",
    "    mov r10, rdi",
    "    mov r11, rdi",
    "    mov r12, rdi",
    "    mov r13, rdi",
    "    mov r14, rdi",
    "    mov r15, rdi",
    "    cmp qword ptr [rip + HOSTILE_ROUND + 16], 2",
    "    je 8f",
    "    ja 9f",
    ".global hostile_fault_memory",
    "hostile_fault_memory:",
    "    mov rdi, [0x60000123]",
    "8:",
    ".global hostile_fault_instruction",
    "hostile_fault_instruction:",
    "    hlt",
    "9:  mov qword ptr [rip + HOSTILE_ROUND + 24], 0",
    ".global hostile_fault_divide",
    "hostile_fault_divide:",
    "    div qword ptr [rip + HOSTILE_ROUND + 24]",
    "    ret",
    "6:",
    ".global hostile_fault_avx",
    "hostile_fault_avx:",
    "    vxorps ymm0, ymm0, ymm0",
    "    ret",
    "7:",
    ".global hostile_fault_mmx",
    "hostile_fault_mmx:",
    "    movq mm0, rdi",
    "    emms",
    "    ret",
);

unsafe extern "C" {
    fn hostile_round();
    static hostile_round_call: u8;
    static hostile_round_spin: u8;
    static hostile_round_keep: u8;
    fn hostile_filled_fault(pattern: u64, kind: u64);
    static hostile_fault_memory: u8;
    static hostile_fault_instruction: u8;
    static hostile_fault_divide: u8;
    static hostile_fault_avx: u8;
    static hostile_fault_mmx: u8;
}

/// The kinds a unit that faults is told, beyond the three of the ABI.
const AVX: u64 = 4;
const MMX: u64 = 5;

/// A unit that faults at once, every register loaded: parameter 0 the kind, parameter 1 the
/// byte of its pattern. It writes where it is to fault to `CURRENT`; result 0 is set if it ran on.
pub(crate) fn filled_fault(page: Page) -> ! {
    let kind = page.parameter(0);
    let at = match kind {
        fault::MEMORY => crate::NOT_MAPPED,
        fault::INSTRUCTION => &raw const hostile_fault_instruction as u64,
        fault::DIVIDE => &raw const hostile_fault_divide as u64,
        AVX => &raw const hostile_fault_avx as u64,
        _ => &raw const hostile_fault_mmx as u64,
    };
    let _ = &raw const hostile_fault_memory;
    page.set(slot::CURRENT, at);
    // SAFETY: none is claimed for the instruction that is to fault; the rest of the code
    // keeps what a function called from Rust must keep only where it returns, and it returns
    // only from the two instructions that load no register but `mm0` and `ymm0`.
    unsafe { hostile_filled_fault(repeated(page.parameter(1)), kind) };
    page.set_result(0, 1);
    idle()
}

/// What the page holds beyond its results.
mod at {
    /// Parameters: the unit's pattern, how many rounds, the ticks of a microsecond, whether it
    /// can use the MMX registers, and which of the two it is.
    pub const PATTERN: usize = 1;
    pub const ROUNDS: usize = 2;
    pub const RATE: usize = 3;
    pub const MMX: usize = 4;
    pub const WHICH: usize = 5;
    /// How many rounds were system calls and how many spins; how many of each another unit's
    /// fault fell into, and how many of the spins the other unit ran in.
    pub const CALLS: usize = 64;
    pub const SPINS: usize = 65;
    pub const CALLS_AROUND_FAULT: usize = 66;
    pub const SPINS_AROUND_FAULT: usize = 67;
    pub const SPINS_AROUND_TURN: usize = 68;
    /// The first register that was not as it should be: whether, the round, the register (16
    /// and up: an SSE register's half, 48 and up: an MMX register), what it held, what it was
    /// to hold (`ANY`: only no kernel address and no other pattern), and the call's number.
    pub const WRONG: usize = 70;
    /// What `rcx`, `r11` and, after a refused call, `rdx` held, and the whole of the flags
    /// after a system call: how many values in all, and the first four different ones of each.
    pub const LOST: usize = 80;
    /// A status that was not the call's.
    pub const STATUS: usize = 100;
    /// The page both units and `t` share: each unit's round, and how many units have faulted.
    pub const SHARED: u64 = 0x4800_0000;
}

const ANY: u64 = 0x414E_5900_414E_5900;

/// BS-54's `a` and `b`. Handles: 1 itself, 2 an endpoint another unit answers, 3 the page the
/// two share.
pub(crate) fn registers(page: Page) -> ! {
    let pattern = repeated(page.parameter(at::PATTERN - 1));
    let rounds = page.parameter(at::ROUNDS - 1);
    let which = page.parameter(at::WHICH - 1) as usize;
    let others: [u64; 2] = match which {
        0 => [repeated(PATTERNS[1]), repeated(PATTERNS[2])],
        _ => [repeated(PATTERNS[0]), repeated(PATTERNS[2])],
    };
    if images::mapped(3, at::SHARED).is_err() {
        page.set(slot::STAGE, 9);
        idle()
    }
    let shared = Page(at::SHARED);
    // SAFETY: this unit has one thread, and the code of a round is not running now.
    let round = unsafe { &mut *HOSTILE_ROUND.get() };
    round.pattern = [pattern; 2];
    round.mmx = page.parameter(at::MMX - 1);
    // How many turns of the spin's loop last `SPIN_MICROSECONDS`: measured on 200,000 turns,
    // the least of five.
    let mut least = u64::MAX;
    for _ in 0..5 {
        round.load = [pattern; 16];
        round.spin = 1;
        round.path = &raw const hostile_round_spin as u64;
        round.segments = [segments(which); 4];
        round.flags = FLAGS[which] | FLAGS_MORE[which] | FLAGS_ALWAYS;
        round.turns = 200_000;
        let began = rdtsc();
        // SAFETY: the code keeps what a function called from Rust must keep, and uses only
        // the static above.
        unsafe { hostile_round() };
        least = least.min(rdtsc() - began);
    }
    let turns = 200_000 * SPIN_MICROSECONDS * page.parameter(at::RATE - 1) / least.max(1);
    for n in [at::CALLS, at::SPINS, at::CALLS_AROUND_FAULT, at::SPINS_AROUND_FAULT, at::SPINS_AROUND_TURN, at::WRONG, at::STATUS] {
        page.set(n, 0);
    }
    for n in 0..20 {
        page.set(at::LOST + n, 0);
    }
    let mut own_stamp = Stamp::empty();
    let mut facts = [0u64; 10];
    let (sent, mut answer) = ([0u64; 1], [0u64; 1]);
    page.set(slot::STAGE, 1);
    crate::wait_go(page, 1);
    for n in 0..rounds {
        let (faults_before, turn_before) = (shared.get(2), shared.get(1 - which));
        let mut arguments = Call {
            send: Message { bytes: sent.as_ptr() as u64, length: 8, capabilities: 0, capability_count: 0 },
            reply: dromos_test_units::buffer(&mut answer, &mut []),
            reply_length: 0,
            reply_capability_count: 0,
            stamp: Stamp::empty(),
        };
        round.load = [pattern; 16];
        // Every other spin keeps the flags, and counts in `rcx`.
        round.spin = if n % SPIN_EVERY != SPIN_EVERY - 1 { 0 } else { 1 + n / SPIN_EVERY % 2 };
        round.path = match round.spin {
            0 => &raw const hostile_round_call as u64,
            1 => &raw const hostile_round_spin as u64,
            _ => &raw const hostile_round_keep as u64,
        };
        round.segments = [segments(which); 4];
        round.flags = FLAGS[which] | FLAGS_MORE[which] | FLAGS_ALWAYS;
        round.turns = turns;
        // The number, the three arguments, and the status the call is to return.
        let (number, status) = match n % 7 {
            _ if round.spin != 0 => (pattern, 0),
            0 => (call::YIELD, 0),
            1 => {
                round.load[5] = &raw mut own_stamp as u64;
                (call::STAMP, 0)
            }
            2 => (call::DERIVE, Refusal::NoCapability as u64),
            3 => (pattern, Refusal::BadArgument as u64),
            4 => {
                round.load[5] = 1;
                round.load[4] = facts.as_mut_ptr() as u64;
                round.load[RDX] = size_of::<UnitFacts>() as u64;
                (call::READ_UNIT, 0)
            }
            5 => {
                round.load[5] = 2;
                round.load[4] = &raw mut arguments as u64;
                (call::CALL, 0)
            }
            _ => {
                round.load[5] = 1;
                round.load[4] = right::READ;
                (call::DERIVE, 0)
            }
        };
        round.load[RAX] = number;
        let loaded = round.load;
        // SAFETY: as above.
        unsafe { hostile_round() };
        let after = round.after;
        if round.spin == 0 && number == call::DERIVE && status == 0 && after[RAX] == 0 {
            let _ = drop_capability(after[RDX]);
        }
        shared.set(which, n + 1);
        let around_fault = shared.get(2) != faults_before;
        if round.spin != 0 {
            page.set(at::SPINS, page.get(at::SPINS) + 1);
            page.set(at::SPINS_AROUND_FAULT, page.get(at::SPINS_AROUND_FAULT) + around_fault as u64);
            page.set(at::SPINS_AROUND_TURN, page.get(at::SPINS_AROUND_TURN) + (shared.get(1 - which) != turn_before) as u64);
        } else {
            page.set(at::CALLS, page.get(at::CALLS) + 1);
            page.set(at::CALLS_AROUND_FAULT, page.get(at::CALLS_AROUND_FAULT) + around_fault as u64);
        }
        // What each register was to hold.
        let wrong = |register: usize, held: u64, expected: u64| {
            let foreign = |value: u64| {
                value >= UPPER_START
                    || others.contains(&value)
                    || others.iter().any(|other| (value >> 32) == (other >> 32) || value as u32 == *other as u32)
            };
            let bad = if expected == ANY { foreign(held) } else { held != expected };
            if bad && page.get(at::WRONG) == 0 {
                page.set(at::WRONG + 1, n);
                page.set(at::WRONG + 2, register as u64);
                page.set(at::WRONG + 3, held);
                page.set(at::WRONG + 4, expected);
                page.set(at::WRONG + 5, if round.spin != 0 { PENDING } else { number });
                page.set(at::WRONG, 1);
            }
        };
        for register in 0..16 {
            let expected = match register {
                RSP => round.stack,
                RAX if round.spin == 0 => {
                    if after[RAX] != status && page.get(at::STATUS) == 0 {
                        page.set(at::STATUS + 1, n);
                        page.set(at::STATUS + 2, number);
                        page.set(at::STATUS + 3, after[RAX]);
                        page.set(at::STATUS, 1);
                    }
                    ANY
                }
                RCX | R11 | RDX if round.spin == 0 => ANY,
                RCX if round.spin == 2 => ANY,
                _ => loaded[register],
            };
            wrong(register, after[register], expected);
        }
        if round.spin == 0 {
            // What the lost registers held, and `rdx` where the call returns no value.
            let note = |which: usize, value: u64| {
                let base = at::LOST + 5 * which;
                let seen = page.get(base) as usize;
                if (0..seen.min(4)).all(|k| page.get(base + 1 + k) != value) {
                    if seen < 4 {
                        page.set(base + 1 + seen, value);
                    }
                    page.set(base, seen as u64 + 1);
                }
            };
            note(3, round.flags_after);
            note(0, after[RCX]);
            note(1, after[R11]);
            if after[RAX] != 0 || matches!(number, call::YIELD | call::STAMP | call::CALL) {
                note(2, after[RDX]);
            }
        }
        for (register, &held) in round.segments_after.iter().enumerate() {
            wrong(56 + register, held, segments(which));
        }
        // The flags a unit may set, after a system call and after the spin that keeps them.
        if round.spin != 1 {
            wrong(60, round.flags_after & FLAGS_SETTABLE, FLAGS[which]);
        }
        for (register, halves) in round.sse.iter().enumerate() {
            wrong(16 + 2 * register, halves[0], pattern);
            wrong(17 + 2 * register, halves[1], pattern);
        }
        if round.mmx != 0 {
            for (register, &held) in round.mm.iter().enumerate() {
                wrong(48 + register, held, pattern);
            }
        }
    }
    page.set(slot::STAGE, 2);
    idle()
}

/// The name of a register as `at::WRONG` numbers them.
struct Register(u64);

impl core::fmt::Display for Register {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        match self.0 {
            n @ 0..16 => f.write_str(NAMES[n as usize]),
            n @ 16..48 => write!(f, "the {} half of xmm{}", if n % 2 == 0 { "low" } else { "high" }, (n - 16) / 2),
            n @ 48..56 => write!(f, "mm{}", n - 48),
            n @ 56..60 => f.write_str(["ds", "es", "fs", "gs"][n as usize - 56]),
            _ => f.write_str("the flags a unit may set"),
        }
    }
}

/// One unit that faults, its registers loaded: what its fault message said, or `None` if it
/// ran on.
fn faults_once(t: &T, memory: u64, page: Page, endpoint: u64, kind: u64, taken: &mut u64) -> Result<Option<(u64, u64)>, dromos_test_units::Why> {
    page.set(slot::PARAMETER, kind);
    page.set(slot::PARAMETER + 1, PATTERNS[2]);
    page.set(slot::CURRENT, 0);
    page.set_result(0, PENDING);
    let unit = match make(&Make { fault: endpoint, ..Make::plain(QUOTA, 10) }, &[Pass { handle: memory, rights: PAGE_RIGHTS }]) {
        Ok(unit) => unit,
        Err(refusal) => fail!("create-unit for a unit that is to fault was refused {}", refusal.name()),
    };
    let outcome = (|| {
        let id = need!("t's read-unit on a unit that is to fault", facts_of(unit)).id;
        if kind >= AVX {
            // It may run on: then it says so.
            if crate::poll(t, dromos_test_units::START_WAIT, || FAULT_SEEN.load(Relaxed) != *taken || page.result(0) != PENDING)?
                && page.result(0) != PENDING
            {
                return Ok(None);
            }
        }
        fault_message(t, "a unit that was to fault", id, taken).map(Some)
    })();
    let _ = end(unit);
    let _ = drop_capability(unit);
    outcome
}

pub(crate) fn bs_54(t: &mut T) -> Outcome {
    let rate = calibrate(t)?;
    let endpoint = served()?;
    let mut taken = FAULT_SEEN.load(Relaxed);
    let (fault_memory, fault_page) = t.page(role::FILLED_FAULT)?;
    // Which registers there are for a unit.
    match faults_once(t, fault_memory, fault_page, endpoint, AVX, &mut taken)? {
        Some((fault::INSTRUCTION, _)) => {}
        Some((kind, address)) => fail!("a unit that executed an AVX instruction faulted with the kind {} at {address:#x}, not instruction", dromos_test_units::kind_name(kind)),
        None => fail!("a unit can execute an AVX instruction: it has registers of 256 bits, which this test does not load"),
    }
    let mmx = match faults_once(t, fault_memory, fault_page, endpoint, MMX, &mut taken)? {
        None => 1,
        Some((fault::INSTRUCTION, _)) => 0,
        Some((kind, address)) => fail!("a unit that executed an MMX instruction faulted with the kind {} at {address:#x}", dromos_test_units::kind_name(kind)),
    };
    // The unit that answers the calls, and the page the two share with t.
    let answered = t.endpoint()?;
    let (serves_memory, serves_page) = t.page(role::SERVES)?;
    t.unit("the unit that answers a's and b's calls", QUOTA, 8, &[Pass { handle: serves_memory, rights: PAGE_RIGHTS }, Pass { handle: answered, rights: right::RECEIVE }])?;
    let (shared_memory, shared_at) = t.memory(1)?;
    let shared = Page(shared_at);
    let mut pages = [Page(ROLE_PAGE); 2];
    for which in 0..2 {
        let (memory, page) = t.page(role::REGISTERS)?;
        page.set(at::PATTERN, PATTERNS[which]);
        page.set(at::ROUNDS, ROUNDS);
        page.set(at::RATE, rate / 1000);
        page.set(at::MMX, mmx);
        page.set(at::WHICH, which as u64);
        t.unit(
            if which == 0 { "a" } else { "b" },
            QUOTA,
            30,
            &[
                Pass { handle: memory, rights: PAGE_RIGHTS },
                Pass { handle: ITSELF, rights: right::READ },
                Pass { handle: answered, rights: right::CALL },
                Pass { handle: shared_memory, rights: PAGE_RIGHTS },
            ],
        )?;
        pages[which] = page;
    }
    t.started(&[("a", pages[0]), ("b", pages[1]), ("the unit that answers", serves_page)], 1)?;
    for page in pages {
        page.set(slot::GO, 1);
    }
    // While they run: units that fault, each kind in turn, their registers loaded.
    let mut faulted = [0u64; 4];
    while pages.iter().any(|page| page.get(slot::STAGE) == 1) {
        let kind = 1 + (faulted[0] % 3);
        let Some((said, address)) = faults_once(t, fault_memory, fault_page, endpoint, kind, &mut taken)? else {
            fail!("a unit that was to fault ran on")
        };
        if said != kind || address != fault_page.get(slot::CURRENT) {
            fail!(
                "a unit that was to fault with the kind {} at {:#x} faulted with {} at {address:#x}",
                dromos_test_units::kind_name(kind),
                fault_page.get(slot::CURRENT),
                dromos_test_units::kind_name(said)
            );
        }
        faulted[0] += 1;
        faulted[kind as usize] += 1;
        shared.set(2, faulted[0]);
    }
    for (which, page) in pages.into_iter().enumerate() {
        let name = ["a", "b"][which];
        if page.get(slot::STAGE) != 2 {
            fail!("{name} could not map the page it shares with {}", ["b", "a"][which]);
        }
        let lost = |n: usize| page.get(at::LOST + n);
        println!(
            "hostile: BS-54 {name}: {} system calls, {} around another unit's fault; {} spins, {} around the other's turn and {} around a fault; rcx held {} values, first {:#x} {:#x} {:#x} {:#x}; r11 {} values, first {:#x} {:#x} {:#x} {:#x}; rdx where no value is returned {} values, first {:#x} {:#x} {:#x} {:#x}; the flags after a system call {} values, first {:#x} {:#x} {:#x} {:#x}, loaded as {:#x}",
            page.get(at::CALLS),
            page.get(at::CALLS_AROUND_FAULT),
            page.get(at::SPINS),
            page.get(at::SPINS_AROUND_TURN),
            page.get(at::SPINS_AROUND_FAULT),
            lost(0), lost(1), lost(2), lost(3), lost(4),
            lost(5), lost(6), lost(7), lost(8), lost(9),
            lost(10), lost(11), lost(12), lost(13), lost(14),
            lost(15), lost(16), lost(17), lost(18), lost(19), FLAGS[which] | FLAGS_MORE[which] | FLAGS_ALWAYS,
        );
        if page.get(at::WRONG) != 0 {
            let (round, register, held, expected, number) =
                (page.get(at::WRONG + 1), Register(page.get(at::WRONG + 2)), page.get(at::WRONG + 3), page.get(at::WRONG + 4), page.get(at::WRONG + 5));
            let around = if number == PENDING { "a spin" } else { "a system call" };
            if expected == ANY {
                fail!("in {name}'s round {round}, after {around} (number {number:#x}), {register} held {held:#x}: an address in the kernel's half, or another unit's pattern");
            }
            fail!("in {name}'s round {round}, after {around} (number {number:#x}), {register} held {held:#x}, not {expected:#x}");
        }
        if page.get(at::STATUS) != 0 {
            fail!(
                "in {name}'s round {}, the system call {:#x} returned {}, which is not what it is to return",
                page.get(at::STATUS + 1),
                page.get(at::STATUS + 2),
                status_name(page.get(at::STATUS + 3))
            );
        }
        if page.get(at::CALLS) + page.get(at::SPINS) != ROUNDS {
            fail!("{name} made {} rounds, not {ROUNDS}", page.get(at::CALLS) + page.get(at::SPINS));
        }
        let around = [page.get(at::CALLS_AROUND_FAULT) + page.get(at::SPINS_AROUND_FAULT), page.get(at::SPINS_AROUND_TURN)];
        if around[0] < LEAST_AROUND || around[1] < LEAST_AROUND {
            fail!(
                "{name} was resumed after another unit's fault in {} rounds and after the other's turn in {} spins: fewer than {LEAST_AROUND}",
                around[0],
                around[1]
            );
        }
    }
    println!(
        "hostile: BS-54 {} units faulted meanwhile, their registers loaded with {:#x}: memory {}, instruction {}, divide {}; MMX registers {}; an AVX instruction faults",
        faulted[0],
        PATTERNS[2],
        faulted[1],
        faulted[2],
        faulted[3],
        if mmx == 1 { "loaded too" } else { "not usable by a unit" }
    );
    let _ = NO_HANDLE;
    Ok(())
}
