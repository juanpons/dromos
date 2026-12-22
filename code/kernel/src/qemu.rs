//! How a test run learns the outcome: QEMU's `isa-debug-exit` device at port 0xF4.
//!
//! QEMU exits with `(value << 1) | 1`, so a pass is exit code 33 and a failure 35. Without the
//! device the write does nothing and the caller goes on to halt.

use crate::arch::outb;

const DEBUG_EXIT: u16 = 0xF4;

pub fn exit(passed: bool) {
    outb(DEBUG_EXIT, if passed { 0x10 } else { 0x11 });
}
