//! The first serial port (COM1), polled: the output of the kernel itself, and the console
//! behind a capability (FS-48).

use crate::arch::{Single, inb, outb};
use crate::mem::Rc;
use crate::unit::Thread;
use core::cell::{Cell, RefCell};
use core::fmt;

const COM1: u16 = 0x3F8;

/// 115200 baud, 8 data bits, no parity, one stop bit, no interrupts.
pub fn init() {
    outb(COM1 + 1, 0x00); // no interrupts
    outb(COM1 + 3, 0x80); // divisor latch
    outb(COM1, 0x01); // divisor 1: 115200 baud
    outb(COM1 + 1, 0x00);
    outb(COM1 + 3, 0x03); // 8N1
    outb(COM1 + 2, 0xC7); // FIFOs on and cleared
    outb(COM1 + 4, 0x03); // DTR, RTS
}

fn put(byte: u8) {
    // Wait for the transmit register to empty, but not for ever: a machine without the port
    // must still boot.
    for _ in 0..100_000 {
        if inb(COM1 + 5) & 0x20 != 0 {
            break;
        }
    }
    outb(COM1, byte);
}

/// Bytes as they are, with a carriage return before each line feed.
pub fn write(bytes: &[u8]) {
    for &byte in bytes {
        if byte == b'\n' {
            put(b'\r');
        }
        put(byte);
    }
}

/// Whose the console is: the thread whose `write-console` is being sent, and how many of
/// its bytes are out. The console is one writer's at a time, so that a write sent in pieces
/// appears whole (FS-48, FS-56).
struct Console {
    writer: RefCell<Option<Rc<Thread>>>,
    sent: Cell<usize>,
}

static CONSOLE: Single<Console> = Single::new(Console { writer: RefCell::new(None), sent: Cell::new(0) });

/// Gives the console to `thread` for one write: how many bytes of that write are out, or
/// none when it is another's, whose write is not out yet. A writer whose unit runs no more
/// has lost it, and what it had begun stays as far as it came.
pub fn take(thread: &Rc<Thread>) -> Option<usize> {
    let mut writer = CONSOLE.writer.borrow_mut();
    match &*writer {
        Some(other) if other.same(thread) => {}
        Some(other) if other.unit.runs() => return None,
        _ => {
            *writer = Some(thread.clone());
            CONSOLE.sent.set(0);
        }
    }
    Some(CONSOLE.sent.get())
}

/// Whether the port takes a byte now.
pub fn ready() -> bool {
    inb(COM1 + 5) & 0x20 != 0
}

/// Sends the writer's next byte, to a port that is ready; a line feed with its carriage
/// return.
pub fn send(byte: u8) {
    if byte == b'\n' {
        outb(COM1, b'\r');
    }
    outb(COM1, byte);
    CONSOLE.sent.set(CONSOLE.sent.get() + 1);
}

/// The write is out, or given up: the console is no one's.
pub fn release() {
    CONSOLE.writer.borrow_mut().take();
    CONSOLE.sent.set(0);
}

/// A thread is no more: if the console was its, it is no one's.
pub fn forget(thread: &Rc<Thread>) {
    if CONSOLE.writer.borrow().as_ref().is_some_and(|writer| writer.same(thread)) {
        release();
    }
}

pub struct Serial;

impl fmt::Write for Serial {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        write(text.as_bytes());
        Ok(())
    }
}
