//! What a native unit is linked with: its entry, the system calls as functions, and a console
//! writer. A unit defines `fn main(capabilities: u64)` with `#[unsafe(no_mangle)]`; the
//! capabilities it was passed are handles 0, 1, 2… in the order its creator named them.

#![no_std]

pub use abi;
use abi::{Call, CreateUnit, Message, Receive, Refusal, Stamp, UnitFacts, call};
use core::arch::asm;
use core::fmt;
use core::sync::atomic::{AtomicU64, Ordering};

unsafe extern "Rust" {
    fn main(capabilities: u64);
}

/// Where the kernel starts the unit's first thread, with the number of capabilities in `rdi`
/// and a stack laid out as after a call.
#[unsafe(no_mangle)]
pub extern "C" fn _start(capabilities: u64) -> ! {
    // SAFETY: every unit linked with this crate defines `main` with this signature.
    unsafe { main(capabilities) };
    exit()
}

/// One system call: the status and the value the kernel returned.
#[inline(always)]
pub fn raw(number: u64, a: u64, b: u64, c: u64, d: u64, e: u64, f: u64) -> (u64, u64) {
    let (status, value): (u64, u64);
    // SAFETY: `syscall` enters the kernel, which keeps every register but those named here
    // and touches the unit's memory only where an argument says so.
    unsafe {
        asm!("syscall",
            inlateout("rax") number => status,
            in("rdi") a, in("rsi") b, inlateout("rdx") c => value,
            in("r10") d, in("r8") e, in("r9") f,
            lateout("rcx") _, lateout("r11") _,
            options(nostack));
    }
    (status, value)
}

fn checked(number: u64, a: u64, b: u64, c: u64) -> Result<u64, Refusal> {
    let (status, value) = raw(number, a, b, c, 0, 0, 0);
    match status {
        0 => Ok(value),
        // A status the kernel does not define: report it as the argument's fault.
        other => Err(Refusal::from_status(other).unwrap_or(Refusal::BadArgument)),
    }
}

pub fn exit() -> ! {
    loop {
        raw(call::EXIT, 0, 0, 0, 0, 0, 0);
    }
}

pub fn yield_now() {
    raw(call::YIELD, 0, 0, 0, 0, 0, 0);
}

/// The calling unit's own stamp, without its labels: `Stamp::labels` says how many it holds.
pub fn stamp() -> Result<Stamp, Refusal> {
    stamp_with(&mut [])
}

/// The calling unit's own stamp, and in `labels` its labels in rising order, as many as fit.
pub fn stamp_with(labels: &mut [u64]) -> Result<Stamp, Refusal> {
    let mut stamp = asking(labels);
    checked(call::STAMP, &raw mut stamp as u64, 0, 0)?;
    Ok(stamp)
}

/// A stamp for the kernel to fill, as in a `Call` or a `Receive`, that asks for the sender's
/// labels in `labels`: as many as fit, while `Stamp::labels` says how many the sender holds.
pub fn asking(labels: &mut [u64]) -> Stamp {
    Stamp { labels_to: labels.as_mut_ptr() as u64, labels_most: labels.len() as u64, ..Stamp::empty() }
}

/// Takes `label` out of the calling unit's labels (FS-44). `handle` is a declassify
/// capability for it, or for every label.
pub fn declassify(handle: u64, label: u64) -> Result<(), Refusal> {
    checked(call::DECLASSIFY, handle, label, 0).map(|_| ())
}

/// A declassify capability for `label` alone, derived from `handle`.
pub fn create_declassify(handle: u64, label: u64) -> Result<u64, Refusal> {
    checked(call::CREATE_DECLASSIFY, handle, label, 0)
}

pub fn derive(handle: u64, rights: u64) -> Result<u64, Refusal> {
    checked(call::DERIVE, handle, rights, 0)
}

pub fn drop_capability(handle: u64) -> Result<(), Refusal> {
    checked(call::DROP, handle, 0, 0).map(|_| ())
}

pub fn revoke(handle: u64) -> Result<(), Refusal> {
    checked(call::REVOKE, handle, 0, 0).map(|_| ())
}

/// `unit` is a handle for the calling unit itself with `CREATE`, here and in
/// `create_endpoint` and `start_thread` (FS-9).
pub fn create_memory(unit: u64, pages: u64) -> Result<u64, Refusal> {
    checked(call::CREATE_MEMORY, unit, pages, 0)
}

pub fn map(handle: u64, address: u64, rights: u64) -> Result<(), Refusal> {
    checked(call::MAP, handle, address, rights).map(|_| ())
}

pub fn unmap(handle: u64, address: u64) -> Result<(), Refusal> {
    checked(call::UNMAP, handle, address, 0).map(|_| ())
}

pub fn create_endpoint(unit: u64) -> Result<u64, Refusal> {
    checked(call::CREATE_ENDPOINT, unit, 0, 0)
}

/// Sends and waits for the reply; what arrived is in `arguments`.
pub fn call(handle: u64, arguments: &mut Call) -> Result<(), Refusal> {
    checked(call::CALL, handle, arguments as *mut Call as u64, 0).map(|_| ())
}

pub fn receive(handle: u64, arguments: &mut Receive) -> Result<(), Refusal> {
    checked(call::RECEIVE, handle, arguments as *mut Receive as u64, 0).map(|_| ())
}

pub fn reply(reply: u64, message: &Message) -> Result<(), Refusal> {
    checked(call::REPLY, reply, message as *const Message as u64, 0).map(|_| ())
}

pub fn create_unit(arguments: &CreateUnit) -> Result<u64, Refusal> {
    checked(call::CREATE_UNIT, arguments as *const CreateUnit as u64, 0, 0)
}

pub fn end(handle: u64) -> Result<(), Refusal> {
    checked(call::END, handle, 0, 0).map(|_| ())
}

/// Asks a kernel built with test seams for the seam `which` of `abi::seam`, for the unit
/// `unit` names. Any other kernel refuses it `bad-argument`.
pub fn test_seam(unit: u64, which: u64) -> Result<(), Refusal> {
    test_seam_with(unit, which, 0).map(|_| ())
}

/// As `test_seam`, for a seam that returns a value, such as `abi::seam::UNCHARGED_PAGES`.
pub fn test_seam_value(unit: u64, which: u64) -> Result<u64, Refusal> {
    test_seam_with(unit, which, 0)
}

/// As `test_seam_value`, for a seam that takes an argument, such as the address of
/// `abi::seam::JUMP_TO_UNIT`.
pub fn test_seam_with(unit: u64, which: u64, argument: u64) -> Result<u64, Refusal> {
    checked(call::TEST_SEAM, unit, which, argument)
}

/// A unit's facts and, in `created`, the ids of the units it created, as many as fit.
pub fn read_unit(handle: u64, created: &mut [u64]) -> Result<UnitFacts, Refusal> {
    const MOST: usize = 64;
    #[repr(C)]
    struct Buffer {
        facts: UnitFacts,
        created: [u64; MOST],
    }
    let mut buffer = Buffer {
        facts: UnitFacts { id: 0, creator: 0, quota: 0, given: 0, held: 0, used_nanoseconds: 0, share: 0, state: 0, waiting: 0, created: 0 },
        created: [0; MOST],
    };
    let wanted = created.len().min(MOST);
    let length = size_of::<UnitFacts>() + wanted * 8;
    checked(call::READ_UNIT, handle, &raw mut buffer as u64, length as u64)?;
    created[..wanted].copy_from_slice(&buffer.created[..wanted]);
    Ok(buffer.facts)
}

pub fn start_thread(unit: u64, entry: extern "C" fn() -> !, stack_top: u64) -> Result<(), Refusal> {
    checked(call::START_THREAD, unit, entry as usize as u64, stack_top).map(|_| ())
}

pub fn write_console(handle: u64, bytes: &[u8]) -> Result<(), Refusal> {
    checked(call::WRITE_CONSOLE, handle, bytes.as_ptr() as u64, bytes.len() as u64).map(|_| ())
}

/// The console handle `print!` writes through; none until `set_console`.
static CONSOLE: AtomicU64 = AtomicU64::new(abi::NO_HANDLE);

pub fn set_console(handle: u64) {
    CONSOLE.store(handle, Ordering::Relaxed);
}

/// Collects a line and writes it in one system call, so that lines of two units do not mix.
pub struct Line {
    bytes: [u8; 256],
    used: usize,
}

impl Line {
    pub const fn new() -> Line {
        Line { bytes: [0; 256], used: 0 }
    }

    pub fn flush(&mut self) {
        let handle = CONSOLE.load(Ordering::Relaxed);
        if handle != abi::NO_HANDLE && self.used > 0 {
            let _ = write_console(handle, &self.bytes[..self.used]);
        }
        self.used = 0;
    }
}

impl Default for Line {
    fn default() -> Line {
        Line::new()
    }
}

impl fmt::Write for Line {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for &byte in text.as_bytes() {
            if self.used == self.bytes.len() {
                self.flush();
            }
            self.bytes[self.used] = byte;
            self.used += 1;
        }
        Ok(())
    }
}

/// Writes a line to the console, when the unit holds one and has called `set_console`.
#[macro_export]
macro_rules! println {
    ($($arg:tt)*) => {{
        use core::fmt::Write as _;
        let mut line = $crate::Line::new();
        let _ = writeln!(line, $($arg)*);
        line.flush();
    }};
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    println!("unit: panic: {info}");
    exit()
}
