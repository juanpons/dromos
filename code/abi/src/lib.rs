//! What the kernel and a unit agree on: the system calls' numbers and arguments, the rights,
//! the refusals, and the layout of what is passed in memory. Both are built from this crate,
//! so neither can disagree with the other (ARCHITECTURE.md, "The code").
//!
//! A system call is made with the `syscall` instruction: the number in `rax`, arguments in
//! `rdi`, `rsi`, `rdx`, `r10`, `r8`, `r9`. It returns a status in `rax`, 0 or a refusal's
//! number, and a value in `rdx`. `rcx` and `r11` are lost; every other register is kept.

#![no_std]

pub const PAGE: u64 = 4096;

/// The system calls. The list is closed (FS-9): a number above the last is refused
/// `bad-argument`.
pub mod call {
    /// `exit()`: ends the calling unit.
    pub const EXIT: u64 = 0;
    /// `yield()`: gives up the processor.
    pub const YIELD: u64 = 1;
    /// `stamp(&mut Stamp)`: writes the caller's own [`Stamp`](crate::Stamp), and its labels
    /// where the stamp's `labels_to` says.
    pub const STAMP: u64 = 2;
    /// `derive(handle, rights)`: a new capability for the same object; returns its handle.
    pub const DERIVE: u64 = 3;
    /// `drop(handle)`: empties the slot. What was derived from it stays.
    pub const DROP: u64 = 4;
    /// `revoke(handle)`: empties every capability derived from it; it stays itself.
    pub const REVOKE: u64 = 5;
    /// `create-memory(unit, pages)`: returns a handle with `READ | WRITE | MAP`. `unit` is a
    /// handle for the caller's own unit with `CREATE` (FS-9), here and in `create-endpoint`
    /// and `start-thread`; one for another unit is refused `bad-argument`.
    pub const CREATE_MEMORY: u64 = 6;
    /// `map(handle, address, rights)`: maps the whole object at `address`. `rights` is `READ`
    /// or `READ | WRITE`. A capability maps its object once: to map it twice, derive.
    pub const MAP: u64 = 7;
    /// `unmap(handle, address)`.
    pub const UNMAP: u64 = 8;
    /// `create-endpoint(unit)`: returns a handle with `CALL | RECEIVE`.
    /// The endpoint is destroyed when its creator ends, and when no capability with `RECEIVE`
    /// is left for it, in any table (FS-27): whoever waits on it, and every later call
    /// through a capability for it, gets `ended`.
    pub const CREATE_ENDPOINT: u64 = 9;
    /// `call(handle, &mut Call)`: sends, and waits for the reply.
    pub const CALL: u64 = 10;
    /// `receive(handle, &mut Receive)`: waits for a call.
    pub const RECEIVE: u64 = 11;
    /// `reply(reply handle, &Message)`. A reply that reaches the caller's side spends the
    /// handle (FS-24): delivered, or not delivered for the caller's own doing (its `Call` or
    /// its reply buffers not writable, its table full, its quota spent), which the caller's
    /// `call` then returns while the replier gets success. A reply refused to the replier
    /// leaves the handle as it was: for its own message, or `too-large` for more bytes or
    /// capabilities than the caller's reply buffer takes, and the caller waits on. A reply
    /// handle dropped, or held by a unit that ends, returns `ended` to the caller (FS-27).
    /// When the caller has ended instead, the handle answers `ended` and is its holder's to
    /// drop. A reply handle can be neither derived nor passed on.
    pub const REPLY: u64 = 12;
    /// `create-unit(&CreateUnit)`: returns a handle for the unit with `READ | END | CREATE`.
    pub const CREATE_UNIT: u64 = 13;
    /// `end(handle)`: ends a unit and every unit below it.
    pub const END: u64 = 14;
    /// `read-unit(handle, buffer, length)`: writes [`UnitFacts`](crate::UnitFacts), then as
    /// many ids of the units it created as fit, each 8 bytes.
    pub const READ_UNIT: u64 = 15;
    /// `start-thread(unit, entry, stack)`: a further thread of the calling unit. `stack` is the top
    /// of memory the unit mapped for it; the thread enters as after a call, with its stack
    /// pointer 8 below `stack` rounded down to a multiple of 16.
    pub const START_THREAD: u64 = 16;
    /// `declassify(handle, label)`: takes `label` out of the caller's own labels (FS-44).
    /// `handle` is a declassify capability for that label or for every label; one for another
    /// label is refused `no-right`. A label the caller does not hold changes nothing.
    pub const DECLASSIFY: u64 = 17;
    /// `write-console(handle, bytes, length)`. The bytes of one call appear together on the
    /// serial port, unmixed with another unit's. A long write keeps no other unit from
    /// running (FS-56): the kernel sends it in pieces, other units run in between, and
    /// another unit's write waits until this one is out.
    pub const WRITE_CONSOLE: u64 = 18;
    /// `test-seam(unit, which, argument)`: only in a kernel built with the feature
    /// `test-seams`; any other kernel refuses it `bad-argument` once the handle is judged.
    /// `unit` is a handle for a unit with `END`, the unit the seam is for; `which` is one of
    /// [`seam`](crate::seam); `argument` is what that seam says, else not looked at.
    pub const TEST_SEAM: u64 = 19;
    /// `create-declassify(handle, label)`: returns a declassify capability for `label` alone,
    /// derived from `handle`, which is one for every label, or for that same label.
    pub const CREATE_DECLASSIFY: u64 = 20;
    pub const LAST: u64 = CREATE_DECLASSIFY;
}

/// The rights a capability carries. One set of bits for every kind of object; a kind has
/// only the rights ARCHITECTURE.md lists for it.
pub mod right {
    pub const READ: u64 = 1;
    pub const WRITE: u64 = 2;
    pub const MAP: u64 = 4;
    pub const CALL: u64 = 8;
    pub const RECEIVE: u64 = 16;
    pub const END: u64 = 32;
    /// On a unit alone: to make memory objects, endpoints and threads in it (FS-9).
    pub const CREATE: u64 = 64;
    pub const ALL: u64 = 127;
}

/// Why a system call did nothing. The numbers are what `rax` returns; 0 is success.
#[repr(u64)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refusal {
    NoCapability = 1,
    NoRight = 2,
    OverQuota = 3,
    TooLarge = 4,
    Ended = 5,
    NotCleared = 6,
    BadArgument = 7,
}

impl Refusal {
    pub fn from_status(status: u64) -> Option<Refusal> {
        Some(match status {
            1 => Refusal::NoCapability,
            2 => Refusal::NoRight,
            3 => Refusal::OverQuota,
            4 => Refusal::TooLarge,
            5 => Refusal::Ended,
            6 => Refusal::NotCleared,
            7 => Refusal::BadArgument,
            _ => return None,
        })
    }

    /// The name FUNCTIONAL-SPECS.md gives it.
    pub fn name(self) -> &'static str {
        match self {
            Refusal::NoCapability => "no-capability",
            Refusal::NoRight => "no-right",
            Refusal::OverQuota => "over-quota",
            Refusal::TooLarge => "too-large",
            Refusal::Ended => "ended",
            Refusal::NotCleared => "not-cleared",
            Refusal::BadArgument => "bad-argument",
        }
    }
}

/// The limits of a message (FS-25).
pub const MESSAGE_BYTES: u64 = 4096;
pub const MESSAGE_CAPABILITIES: u64 = 8;
/// The longest lineage identity.
pub const LINEAGE_BYTES: usize = 64;
/// The most labels a unit holds (FS-62), and the most its clearance lists.
pub const LABELS_MOST: u64 = 256;
pub const CLEARANCE_MOST: u64 = 1024;
/// As [`CreateUnit::clearance_count`]: the unit is cleared for every label. Only a creator
/// that is itself cleared for every label can give it; the first unit is.
pub const EVERY_LABEL: u64 = u64::MAX;
/// A handle that names nothing, where an argument is optional.
pub const NO_HANDLE: u64 = u64::MAX;
/// In a [`Pass`], in place of a handle: the new unit itself. The unit starts with a
/// capability for itself with the rights named, which must be within `READ | CREATE`, derived
/// from the one its creator gets: the creator's `revoke` on its handle takes it away.
pub const ITSELF: u64 = u64::MAX - 1;
/// Set on a handle among a message's capabilities, it asks that the capability be moved, not
/// copied (FS-12): `handle | MOVE`. On delivery the receiver holds it in the sender's place,
/// with what was derived from it, and the sender's handle names nothing; whatever the sender
/// mapped through it is unmapped. A message that is refused moves nothing. A handle named
/// twice in one message, one of them to be moved, is refused `bad-argument`. No handle the
/// kernel returns has this bit set; anywhere else a handle with it names nothing.
///
/// A move is done in one step of the delivery, so what it may take with it is bounded
/// (FS-56): a capability from which more than [`MOVED_MOST_DERIVED`] capabilities are derived
/// directly, or through which more than [`MOVED_MOST_PAGES`] pages are mapped, is refused
/// `too-large` to its sender, once every handle of the message is judged. Unmapped, or with
/// its derivations dropped or revoked, it moves.
pub const MOVE: u64 = 1 << 31;
pub const MOVED_MOST_DERIVED: u64 = 64;
pub const MOVED_MOST_PAGES: u64 = 256;

/// How a unit starts. Its first thread enters the image's entry with the number of
/// capabilities it was passed in `rdi`; they are handles 0, 1, 2… in the order its creator
/// named them. The kernel gives it a stack of [`STACK_BYTES`] ending at [`STACK_TOP`].
pub const STACK_TOP: u64 = 0x0000_7FFF_FFF0_0000;
pub const STACK_BYTES: u64 = 64 * 1024;
/// Where a unit's addresses end: nothing can be mapped at or above it.
pub const USER_END: u64 = 0x0000_7FFF_FFFF_F000;

/// The handles the first unit starts with.
pub mod first {
    /// The console, with `WRITE`.
    pub const CONSOLE: u64 = 0;
    /// The first unit itself, with `READ | CREATE`.
    pub const SELF: u64 = 1;
    /// The authority to name a lineage identity (FS-40).
    pub const NAME_LINEAGE: u64 = 2;
    /// The memory object holding what the boot loader handed the kernel, the first unit's
    /// own image, with `READ | MAP`.
    pub const IMAGE: u64 = 3;
    /// A declassify capability for every label (FS-44).
    pub const DECLASSIFY: u64 = 4;
    pub const COUNT: u64 = 5;
}

/// What the kernel attaches to a message on delivery, and what `stamp` returns: who sent it,
/// as the kernel holds it at delivery (FS-37). For a call it is the caller's, with the labels
/// it held before the delivery; for a reply the replier's.
///
/// The first unit has no label, the lineage identity of length 0, and is cleared for every
/// label.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Stamp {
    pub unit: u64,
    /// The lineage identity: `lineage_length` bytes, and zeros after them.
    pub lineage_length: u64,
    pub lineage: [u8; LINEAGE_BYTES],
    /// How many labels the sender holds.
    pub labels: u64,
    /// Set by the receiver before the call: where the kernel is to write the sender's
    /// labels, 8 bytes each in rising order, and the most it is to write. It writes the
    /// first `labels_most` of them when there are more; 0 and 0 ask for none.
    pub labels_to: u64,
    pub labels_most: u64,
}

impl Stamp {
    pub const fn empty() -> Stamp {
        Stamp { unit: 0, lineage_length: 0, lineage: [0; LINEAGE_BYTES], labels: 0, labels_to: 0, labels_most: 0 }
    }
}

/// Labels and clearance (FS-41 to FS-44, FS-62). A label is a 64-bit number. A unit has
/// labels, at most [`LABELS_MOST`], and a clearance, a list of at most [`CLEARANCE_MOST`]
/// labels or every label; its labels are always within its clearance.
///
/// On every delivery the kernel checks the sender's labels against the receiver's clearance:
/// a call's caller against the receiver, a reply's replier against the caller, a fault
/// message's unit against the receiver. If cleared, the receiver's labels become its own and
/// the sender's together; if that would be more than [`LABELS_MOST`], the delivery is
/// refused `over-quota`. Not cleared, it is refused `not-cleared`. `not-cleared` is decided
/// first, then `over-quota`, then whether the message fits (`too-large`). Either way nothing
/// of the message arrives:
/// - a call: the caller's `call` returns the refusal, and the receiver waits on;
/// - a reply: the replier's `reply` returns the refusal, the handle is spent, and the
///   caller's `call` returns the same refusal;
/// - a fault message: the faulted unit is ended, as when it has no fault endpoint.

/// The bytes and capabilities of one message: addresses in the sender's memory.
/// `capabilities` is the address of `capability_count` handles, 8 bytes each; each is copied
/// to the receiver, or moved when it carries [`MOVE`].
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Message {
    pub bytes: u64,
    pub length: u64,
    pub capabilities: u64,
    pub capability_count: u64,
}

/// Where a message is to be put: the most bytes and capabilities the receiver takes (FS-57).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Buffer {
    pub bytes: u64,
    pub most_bytes: u64,
    pub capabilities: u64,
    pub most_capabilities: u64,
}

/// The argument of `call`. The kernel writes `reply_length` onwards when the reply arrives.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Call {
    pub send: Message,
    pub reply: Buffer,
    pub reply_length: u64,
    pub reply_capability_count: u64,
    pub stamp: Stamp,
}

/// The argument of `receive`. The kernel writes `length` onwards on delivery.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Receive {
    pub buffer: Buffer,
    pub length: u64,
    pub capability_count: u64,
    /// The handle to pass to `reply`, valid once (FS-24).
    pub reply: u64,
    pub stamp: Stamp,
}

/// One capability a creator passes to a new unit: one it holds, or [`ITSELF`].
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Pass {
    pub handle: u64,
    pub rights: u64,
}

/// The argument of `create-unit`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CreateUnit {
    /// A memory object holding the image, a statically linked ELF executable; needs `READ`.
    pub image: u64,
    /// The memory quota in bytes, a multiple of [`PAGE`], and the processor share in percent.
    pub quota: u64,
    pub share: u64,
    /// The lineage identity, at most [`LINEAGE_BYTES`], and a handle for `name-lineage` or
    /// [`NO_HANDLE`] (FS-40). With the handle the unit gets the identity named, of any length;
    /// with [`NO_HANDLE`] it gets its creator's, whatever is named here.
    pub lineage: u64,
    pub lineage_length: u64,
    pub name_lineage: u64,
    /// Labels and clearance, each the address of 64-bit numbers, in any order; a number
    /// named twice counts once. The labels must include every label of the creator (FS-43),
    /// else `not-cleared`, and be at most [`LABELS_MOST`], else `over-quota`. The clearance
    /// must be within the creator's and hold all of the unit's labels, else `not-cleared`; `clearance_count`
    /// may be [`EVERY_LABEL`]. More than [`CLEARANCE_MOST`] numbers named, as labels or as
    /// clearance, is refused `over-quota` unread.
    pub labels: u64,
    pub label_count: u64,
    pub clearance: u64,
    pub clearance_count: u64,
    /// The endpoint the unit's faults go to (FS-45), or [`NO_HANDLE`]; needs `CALL`.
    pub fault: u64,
    /// The address of `pass_count` [`Pass`]: the capabilities the unit starts with.
    pub pass: u64,
    pub pass_count: u64,
}

/// A unit's state, in [`UnitFacts`].
pub mod state {
    pub const RUNNING: u64 = 0;
    pub const FAULTED: u64 = 1;
}

/// What `read-unit` writes (FS-33). The ids of the units it created follow it in the buffer.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct UnitFacts {
    pub id: u64,
    /// 0 for the first unit.
    pub creator: u64,
    /// The memory quota it was given, in bytes.
    pub quota: u64,
    /// How much of the quota is given to units it created and not yet back (FS-31, FS-32).
    pub given: u64,
    /// The memory it holds itself, in bytes: what it created and mapped, and what the kernel
    /// keeps for it (FS-30). What it has left is `quota - given - held`.
    pub held: u64,
    /// The processor time it has used, by the processor's clock, not by ticks.
    pub used_nanoseconds: u64,
    /// The processor share it keeps, in percent: what it was given less what it gave to
    /// units it created and has not back (FS-36).
    pub share: u64,
    pub state: u64,
    /// How many of its threads wait in a `call` or a `receive` now.
    pub waiting: u64,
    /// How many units it created that have not ended; as many ids as fit follow.
    pub created: u64,
}

/// What `test-seam` can be asked for. A seam makes happen, on request, what a test cannot
/// bring about from a unit.
pub mod seam {
    /// For the unit named: the next time one of its threads faults fetching an instruction
    /// at or above [`USER_END`](crate::USER_END), the kernel first does all it does for a
    /// timer interrupt arriving at that point, as if the interrupt had come after the jump
    /// and before the fault. Once, then the seam is spent.
    pub const TICK_BEFORE_FETCH_FAULT: u64 = 1;
    /// The kernel counts the pages it has taken and not given back, and the pages every unit
    /// is charged for, and returns as the call's value how many pages are in use that no
    /// unit is charged for: 0 when the accounts are exact (FS-30). The unit named is not
    /// otherwise used.
    pub const UNCHARGED_PAGES: u64 = 2;
    /// The kernel panics, as for a state it cannot go on from (FS-49). The call does not
    /// return.
    pub const PANIC: u64 = 3;
    /// The kernel reads, in its own code, an address nothing is mapped at: a fault inside
    /// the kernel, which is a panic (FS-49). The call does not return.
    pub const KERNEL_FAULT: u64 = 4;
    /// The kernel's stack runs into the page below it, which is never mapped: the fault
    /// cannot be taken on that stack, the processor raises a double fault, and that is a
    /// panic (FS-49, FS-59). The call does not return.
    pub const DOUBLE_FAULT: u64 = 5;
    /// Returns as the call's value 1 if, at any entry into the kernel since this was last
    /// asked, the kernel found the processor's alignment-check flag set, with which it could
    /// touch a unit's memory (FS-53); else 0. A unit can set the flag; the kernel clears it
    /// on every entry, so the value is 0. The unit named is not otherwise used.
    pub const ALIGNMENT_CHECK: u64 = 6;
    /// The kernel jumps, in kernel mode, to `argument`, an address the caller mapped: a
    /// panic and not an execution (FS-53). The call does not return.
    pub const JUMP_TO_UNIT: u64 = 7;
    /// The kernel reads one byte at `argument`, an address the caller mapped, outside its
    /// routine that copies a checked argument: a panic and not a read (FS-53). The call does
    /// not return.
    pub const READ_UNIT_MEMORY: u64 = 8;
    /// The kernel adds 1 to the largest number, as its own code might by mistake: a panic,
    /// never a wrong value (FS-59). The call does not return.
    pub const OVERFLOW: u64 = 9;
    /// The kernel indexes an array of its own beyond its end: a panic (FS-59). The call does
    /// not return.
    pub const INDEX: u64 = 10;
    /// Returns as the call's value the longest time, in nanoseconds, the kernel has kept
    /// every unit from running in one stretch since this was last asked: from an entry to
    /// the next exit to a unit or the next point where it let a pending timer interrupt in
    /// (FS-56). The unit named is not otherwise used.
    pub const LONGEST_AWAY: u64 = 11;
}

/// The kinds of fault (FS-45).
pub mod fault {
    pub const MEMORY: u64 = 1;
    pub const INSTRUCTION: u64 = 2;
    pub const DIVIDE: u64 = 3;
}

/// The bytes of a fault message (FS-45). When a unit faults it runs no further, its state
/// reads [`state::FAULTED`] until it is ended, and this is delivered on the endpoint its
/// creator named in [`CreateUnit::fault`], to a `receive` like a call: after calls already
/// waiting, and waiting itself until a receiver comes. It carries no capability.
/// [`Receive::stamp`] is the faulted unit's, and [`Receive::reply`] is [`NO_HANDLE`], which no
/// call a unit makes arrives with: that is how a receiver knows the kernel sent it.
///
/// A unit created without a fault endpoint, or whose fault endpoint is destroyed, or whose
/// message meets a receiver taking fewer than 24 bytes, is ended as by `end` instead.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Fault {
    pub unit: u64,
    /// One of [`fault`].
    pub kind: u64,
    /// The address accessed, for [`fault::MEMORY`]; else that of the instruction. An access
    /// to an address in neither half of the address space is [`fault::INSTRUCTION`]: the
    /// processor names no address for it.
    pub address: u64,
}
