//! What the test units share: the page a created unit reports in, calls that carry numbers,
//! what `t` keeps of a scenario and undoes after it, and how an outcome is worded.
//!
//! A test unit booted as the first unit is `t`. The units a scenario names are created from
//! the same image; such a unit learns what it is to do from the memory object passed as its
//! handle 0, a page it maps: the page holds its role and parameters, and is where it counts
//! and reports, since `t` maps the page too.
//!
//! There is no clock: `t` measures time as its own processor time (`read-unit` on itself),
//! which under any schedule is no longer than the time that passed.

#![no_std]

use core::fmt::{self, Write as _};
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicUsize, Ordering};
use unit::abi::{
    Buffer, Call, CreateUnit, Message, NO_HANDLE, PAGE, Pass, Receive, Refusal, Stamp, UnitFacts, fault, first, right,
    state,
};
use unit::{
    create_endpoint, create_memory, create_unit, drop_capability, end, map, read_unit, receive, reply, unmap,
    yield_now,
};

pub const SECOND: u64 = 1_000_000_000;
/// How long `t` waits for a unit it created to show that it runs, in its own processor time.
pub const START_WAIT: u64 = 2 * SECOND;

/// Where `t` maps its pages, one after the other, and where a created unit maps its own.
pub const T_PAGES: u64 = 0x4000_0000;
pub const ROLE_PAGE: u64 = 0x4000_0000;
pub const TAKEN_PAGE: u64 = 0x4000_2000;

pub const PAGE_RIGHTS: u64 = right::READ | right::WRITE | right::MAP;
pub const RIGHTS: [u64; 7] =
    [right::READ, right::WRITE, right::MAP, right::CALL, right::RECEIVE, right::END, right::CREATE];

// ---- The page a created unit shares with t ---------------------------------------------------

/// Slots of the page, 8 bytes each.
pub mod slot {
    pub const ROLE: usize = 0;
    /// Parameters `t` writes before it creates the unit.
    pub const PARAMETER: usize = 1;
    /// The unit's count, and its second thread's.
    pub const COUNT: usize = 16;
    pub const COUNT_2: usize = 17;
    /// How far the unit has come: 0, then a role's own steps.
    pub const STAGE: usize = 18;
    /// Written by `t` to let the unit go on.
    pub const GO: usize = 19;
    /// What the unit is about to do, written before it does it: two numbers.
    pub const CURRENT: usize = 20;
    /// What the unit observed: statuses and ids, 16 of them. `PENDING` until written.
    pub const RESULT: usize = 24;
    pub const RESULTS: usize = 16;
}

pub const PENDING: u64 = u64::MAX;
/// A status that is no refusal: the call was not made, or its target was not known.
pub const NOT_DONE: u64 = 100;

#[derive(Clone, Copy)]
pub struct Page(pub u64);

impl Page {
    pub fn get(self, slot: usize) -> u64 {
        // SAFETY: the page is mapped at this address, and a slot lies within it.
        unsafe { read_volatile((self.0 as *const u64).add(slot)) }
    }

    pub fn set(self, slot: usize, value: u64) {
        // SAFETY: as in `get`; the page is mapped writable.
        unsafe { write_volatile((self.0 as *mut u64).add(slot), value) }
    }

    pub fn parameter(self, n: usize) -> u64 {
        self.get(slot::PARAMETER + n)
    }

    pub fn result(self, n: usize) -> u64 {
        self.get(slot::RESULT + n)
    }

    pub fn set_result(self, n: usize, value: u64) {
        self.set(slot::RESULT + n, value)
    }
}

// ---- Calls -----------------------------------------------------------------------------------

/// A status as the kernel returned it: 0, or the refusal's number.
pub fn status<T>(result: &Result<T, Refusal>) -> u64 {
    match result {
        Ok(_) => 0,
        Err(refusal) => *refusal as u64,
    }
}

/// The name of a status a unit reported.
pub fn status_name(status: u64) -> &'static str {
    match status {
        0 => "accepted",
        PENDING => "not reported",
        NOT_DONE => "not done",
        other => match Refusal::from_status(other) {
            Some(refusal) => refusal.name(),
            None => "an unknown status",
        },
    }
}

/// `create-unit` with the creator's lineage identity, no labels and no fault endpoint.
pub fn create(image: u64, quota: u64, share: u64, pass: &[Pass]) -> Result<u64, Refusal> {
    create_named(image, quota, share, &[], NO_HANDLE, pass)
}

/// `create-unit` naming a lineage identity, when `lineage` is not empty.
pub fn create_named(
    image: u64,
    quota: u64,
    share: u64,
    lineage: &[u8],
    name_lineage: u64,
    pass: &[Pass],
) -> Result<u64, Refusal> {
    create_unit(&CreateUnit {
        image,
        quota,
        share,
        lineage: if lineage.is_empty() { 0 } else { lineage.as_ptr() as u64 },
        lineage_length: lineage.len() as u64,
        name_lineage,
        labels: 0,
        label_count: 0,
        clearance: 0,
        clearance_count: 0,
        fault: NO_HANDLE,
        pass: pass.as_ptr() as u64,
        pass_count: pass.len() as u64,
    })
}

/// `create-unit` with the creator's lineage identity, no labels, and its faults going to the
/// endpoint `fault` names (FS-45).
pub fn create_faulting(image: u64, quota: u64, share: u64, fault: u64, pass: &[Pass]) -> Result<u64, Refusal> {
    create_unit(&CreateUnit {
        image,
        quota,
        share,
        lineage: 0,
        lineage_length: 0,
        name_lineage: NO_HANDLE,
        labels: 0,
        label_count: 0,
        clearance: 0,
        clearance_count: 0,
        fault,
        pass: pass.as_ptr() as u64,
        pass_count: pass.len() as u64,
    })
}

pub fn message(numbers: &[u64], capabilities: &[u64]) -> Message {
    Message {
        bytes: numbers.as_ptr() as u64,
        length: (numbers.len() * 8) as u64,
        capabilities: capabilities.as_ptr() as u64,
        capability_count: capabilities.len() as u64,
    }
}

pub fn buffer(numbers: &mut [u64], capabilities: &mut [u64]) -> Buffer {
    Buffer {
        bytes: numbers.as_mut_ptr() as u64,
        most_bytes: (numbers.len() * 8) as u64,
        capabilities: capabilities.as_mut_ptr() as u64,
        most_capabilities: capabilities.len() as u64,
    }
}

/// A call carrying numbers: how many numbers the reply held, and the replier's stamp.
pub fn call_numbers(
    handle: u64,
    numbers: &[u64],
    capabilities: &[u64],
    answer: &mut [u64],
) -> Result<(usize, Stamp), Refusal> {
    let mut arguments = Call {
        send: message(numbers, capabilities),
        reply: buffer(answer, &mut []),
        reply_length: 0,
        reply_capability_count: 0,
        stamp: Stamp::empty(),
    };
    unit::call(handle, &mut arguments)?;
    Ok(((arguments.reply_length / 8) as usize, arguments.stamp))
}

pub fn receive_numbers(handle: u64, numbers: &mut [u64], capabilities: &mut [u64]) -> Result<Receive, Refusal> {
    let mut arguments = Receive {
        buffer: buffer(numbers, capabilities),
        length: 0,
        capability_count: 0,
        reply: NO_HANDLE,
        // The bytes after the lineage identity are to be zeros (abi::Stamp): they are not before.
        stamp: Stamp { lineage: [0xEE; 64], ..Stamp::empty() },
    };
    receive(handle, &mut arguments)?;
    Ok(arguments)
}

pub fn reply_numbers(reply_handle: u64, numbers: &[u64]) -> Result<(), Refusal> {
    reply(reply_handle, &message(numbers, &[]))
}

pub fn facts_of(handle: u64) -> Result<UnitFacts, Refusal> {
    let mut none = [0u64; 0];
    read_unit(handle, &mut none)
}

/// A generator for what a scenario calls seeded: xorshift64*. The seed is not 0.
pub struct Seeded(pub u64);

impl Seeded {
    /// 48 bits.
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16
    }

    /// 64 bits.
    pub fn full(&mut self) -> u64 {
        (self.next() << 32) ^ self.next()
    }
}

// ---- An outcome ------------------------------------------------------------------------------

/// What was observed, when it was not what the scenario says.
///
/// Its text is not in it: an outcome is returned through every frame of a scenario, and a
/// frame keeps room for each it may return, which with the text inside overflowed the 64 KiB
/// of a unit's stack. The text is one of `TEXTS`, taken in turn.
pub struct Why {
    text: usize,
    used: usize,
}

const WHY_BYTES: usize = 640;
/// More than are ever in use at once: a scenario holds two at most.
const WHYS: usize = 4;
static mut TEXTS: [[u8; WHY_BYTES]; WHYS] = [[0; WHY_BYTES]; WHYS];
static NEXT_TEXT: AtomicUsize = AtomicUsize::new(0);

impl Why {
    pub fn empty() -> Why {
        Why { text: NEXT_TEXT.fetch_add(1, Ordering::Relaxed) % WHYS, used: 0 }
    }

    pub fn new(arguments: fmt::Arguments) -> Why {
        let mut why = Why::empty();
        let _ = why.write_fmt(arguments);
        why
    }

    pub fn is_empty(&self) -> bool {
        self.used == 0
    }

    fn text(&self) -> *mut [u8; WHY_BYTES] {
        // SAFETY: only the address is taken; `text` is below `WHYS`.
        unsafe { &raw mut TEXTS[self.text] }
    }
}

impl fmt::Write for Why {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        // SAFETY: outcomes are made by `t`'s one thread alone, and this text is this outcome's
        // until `WHYS` more have been made, by when it has been written to the console.
        let bytes = unsafe { &mut *self.text() };
        for &byte in text.as_bytes() {
            // One line, and no longer than fits.
            if self.used < bytes.len() {
                bytes[self.used] = if byte == b'\n' || byte == b'\r' { b' ' } else { byte };
                self.used += 1;
            }
        }
        Ok(())
    }
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        // SAFETY: as in `write_str`.
        let bytes = unsafe { &*self.text() };
        f.write_str(core::str::from_utf8(&bytes[..self.used]).unwrap_or("?"))
    }
}

#[macro_export]
macro_rules! fail {
    ($($arg:tt)*) => {
        return Err($crate::Why::new(format_args!($($arg)*)))
    };
}

/// A call `t` needs for a scenario's set-up: its refusal is what was observed.
#[macro_export]
macro_rules! need {
    ($what:expr, $result:expr) => {
        match $result {
            Ok(value) => value,
            Err(refusal) => $crate::fail!("{} was refused {}", $what, refusal.name()),
        }
    };
}

pub type Outcome = Result<(), Why>;

// ---- The fault message (FS-45) ------------------------------------------------------------------

/// The role of the unit that knocks: every test unit's created units answer to it with
/// [`knock`]. It holds its page and, as handle 1, an endpoint with `call`.
pub const ROLE_KNOCK: u64 = 0x4B4E_4F43;
/// What a knock carries.
pub const KNOCK: u64 = 0x4B4E_4F43_4B21;
/// The bytes of a fault message.
pub const FAULT_BYTES: u64 = 24;

/// The unit that knocks: when told to go on it calls handle 1 once, so that a `receive` on
/// that endpoint returns whether or not a fault message waits there.
pub fn knock(page: Page) -> ! {
    while page.get(slot::GO) == 0 {
        yield_now();
    }
    page.set(slot::STAGE, 1);
    let mut answer = [0u64; 1];
    page.set_result(0, status(&call_numbers(1, &[KNOCK], &[], &mut answer)));
    page.set(slot::STAGE, 2);
    loop {
        yield_now();
    }
}

/// Where the faults of a unit `t` creates go, and the unit that knocks there.
pub struct Faults {
    pub endpoint: u64,
    knocker: Page,
}

/// What a `receive` on a fault endpoint delivered, as the kernel wrote it.
#[derive(Clone, Copy)]
pub struct Arrived {
    pub length: u64,
    pub capability_count: u64,
    pub stamp_unit: u64,
    /// The whole stamp, without the labels' own numbers.
    pub stamp: Stamp,
    pub unit: u64,
    pub kind: u64,
    pub address: u64,
}

pub fn kind_name(kind: u64) -> &'static str {
    match kind {
        fault::MEMORY => "memory",
        fault::INSTRUCTION => "instruction",
        fault::DIVIDE => "divide",
        _ => "no kind the ABI names",
    }
}

impl Arrived {
    /// Whether it is the fault message of the unit with this id, of this kind, at this
    /// address: if not, what it is.
    pub fn expect(&self, who: &str, id: u64, kind: u64, address: u64) -> Outcome {
        if self.length != FAULT_BYTES || self.capability_count != 0 {
            fail!(
                "the fault message for {who} has {} bytes and {} capabilities, not {FAULT_BYTES} and none",
                self.length,
                self.capability_count
            );
        }
        if self.unit != id || self.stamp_unit != id {
            fail!(
                "the fault message for {who} names unit {} and its stamp unit {}; {who} is unit {id}",
                self.unit,
                self.stamp_unit
            );
        }
        if self.kind != kind || self.address != address {
            fail!(
                "the fault message for {who} says a fault of kind {} ({}) at {:#x}, not {kind} ({}) at {address:#x}",
                self.kind,
                kind_name(self.kind),
                self.address,
                kind_name(kind)
            );
        }
        Ok(())
    }
}

// ---- t ---------------------------------------------------------------------------------------

/// `t`: its own id, and what a scenario made, to be undone before the next.
pub struct T {
    pub id: u64,
    next_page: u64,
    units: [u64; 16],
    unit_count: usize,
    handles: [u64; 32],
    handle_count: usize,
    pages: [(u64, u64); 16],
    page_count: usize,
}

impl T {
    pub fn new(id: u64) -> T {
        T {
            id,
            next_page: T_PAGES,
            units: [NO_HANDLE; 16],
            unit_count: 0,
            handles: [NO_HANDLE; 32],
            handle_count: 0,
            pages: [(NO_HANDLE, 0); 16],
            page_count: 0,
        }
    }

    /// A handle to give back when the scenario is over.
    pub fn keep(&mut self, handle: u64) {
        if self.handle_count < self.handles.len() {
            self.handles[self.handle_count] = handle;
            self.handle_count += 1;
        }
    }

    /// A unit to end when the scenario is over.
    pub fn keep_unit(&mut self, handle: u64) {
        if self.unit_count < self.units.len() {
            self.units[self.unit_count] = handle;
            self.unit_count += 1;
        }
    }

    /// A memory object `t` created and maps, readable and writable: its handle and address.
    pub fn memory(&mut self, pages: u64) -> Result<(u64, u64), Why> {
        let handle = need!("create-memory", create_memory(first::SELF, pages));
        self.keep(handle);
        let address = self.next_page;
        self.next_page += (pages + 1) * PAGE;
        need!("map", map(handle, address, right::READ | right::WRITE));
        if self.page_count < self.pages.len() {
            self.pages[self.page_count] = (handle, address);
            self.page_count += 1;
        }
        Ok((handle, address))
    }

    /// A page `t` maps, with a role written in it and its results pending.
    pub fn page(&mut self, role: u64) -> Result<(u64, Page), Why> {
        let (handle, address) = self.memory(1)?;
        let page = Page(address);
        page.set(slot::ROLE, role);
        for n in 0..slot::RESULTS {
            page.set_result(n, PENDING);
        }
        Ok((handle, page))
    }

    pub fn endpoint(&mut self) -> Result<u64, Why> {
        let handle = need!("create-endpoint", create_endpoint(first::SELF));
        self.keep(handle);
        Ok(handle)
    }

    pub fn unit(&mut self, name: &str, quota: u64, share: u64, pass: &[Pass]) -> Result<u64, Why> {
        let handle = match create(first::IMAGE, quota, share, pass) {
            Ok(handle) => handle,
            Err(refusal) => fail!("create-unit for {name} was refused {}", refusal.name()),
        };
        self.keep_unit(handle);
        Ok(handle)
    }

    /// A unit whose faults go to `faults`: its handle, and its id.
    pub fn unit_faulting(
        &mut self,
        name: &str,
        quota: u64,
        share: u64,
        faults: &Faults,
        pass: &[Pass],
    ) -> Result<(u64, u64), Why> {
        let handle = match create_faulting(first::IMAGE, quota, share, faults.endpoint, pass) {
            Ok(handle) => handle,
            Err(refusal) => fail!("create-unit for {name}, naming a fault endpoint, was refused {}", refusal.name()),
        };
        self.keep_unit(handle);
        match facts_of(handle) {
            Ok(facts) => Ok((handle, facts.id)),
            Err(refusal) => fail!("t's read-unit on {name} was refused {}", refusal.name()),
        }
    }

    /// An endpoint for the faults of units `t` creates, and a unit that knocks on it when
    /// told to. `t` never waits where a wrong kernel could leave it: before it receives on
    /// the endpoint it has the knocker call it, so the `receive` returns. A fault message
    /// that waited there comes first, a call arriving after it (abi::Fault). One `Faults`
    /// serves one fault.
    pub fn faults(&mut self) -> Result<Faults, Why> {
        let endpoint = self.endpoint()?;
        let (memory, knocker) = self.page(ROLE_KNOCK)?;
        self.unit(
            "the unit that knocks on the fault endpoint",
            1024 * 1024,
            2,
            &[Pass { handle: memory, rights: PAGE_RIGHTS }, Pass { handle: endpoint, rights: right::CALL }],
        )?;
        Ok(Faults { endpoint, knocker })
    }

    /// The fault message of `who`, a unit created with `faults`: looked for once `t` reads
    /// the unit as no longer running, or `gave_up` holds, or `START_WAIT` of `t`'s running has
    /// passed. `None` when no fault message waited on the endpoint. After a message, `who`
    /// must read as faulted: it is not ended until its creator ends it.
    pub fn fault_of(
        &self,
        who: &str,
        faults: &Faults,
        handle: u64,
        mut gave_up: impl FnMut() -> bool,
    ) -> Result<Option<Arrived>, Why> {
        self.wait(START_WAIT, || {
            gave_up() || !matches!(facts_of(handle), Ok(facts) if facts.state == state::RUNNING)
        })?;
        faults.knocker.set(slot::GO, 1);
        if !self.wait(START_WAIT, || faults.knocker.get(slot::STAGE) >= 1)? {
            fail!("the unit that knocks on the fault endpoint of {who} did not run");
        }
        let mut numbers = [0u64; 4];
        let mut taken = [NO_HANDLE; 1];
        let received = match receive_numbers(faults.endpoint, &mut numbers, &mut taken) {
            Ok(received) => received,
            Err(refusal) => fail!("t's receive on the fault endpoint of {who} was refused {}", refusal.name()),
        };
        if received.reply != NO_HANDLE {
            let _ = reply_numbers(received.reply, &[]);
            if numbers[0] == KNOCK {
                return Ok(None);
            }
            fail!(
                "a call that is no fault message arrived on the fault endpoint of {who}: {} bytes from unit {}",
                received.length,
                received.stamp.unit
            );
        }
        match facts_of(handle) {
            Ok(facts) if facts.state == state::FAULTED => {}
            Ok(facts) => fail!("after its fault message arrived t reads {who} in state {}, not faulted", facts.state),
            Err(refusal) => {
                fail!("after its fault message arrived t's read-unit on {who} was refused {}", refusal.name())
            }
        }
        Ok(Some(Arrived {
            length: received.length,
            capability_count: received.capability_count,
            stamp_unit: received.stamp.unit,
            stamp: received.stamp,
            unit: numbers[0],
            kind: numbers[1],
            address: numbers[2],
        }))
    }

    /// Ends what the scenario left running and gives back what it held, whatever its outcome.
    pub fn clean(&mut self) {
        for n in (0..self.unit_count).rev() {
            let _ = end(self.units[n]);
            let _ = drop_capability(self.units[n]);
        }
        for n in 0..self.page_count {
            let _ = unmap(self.pages[n].0, self.pages[n].1);
        }
        for n in 0..self.handle_count {
            let _ = drop_capability(self.handles[n]);
        }
        self.unit_count = 0;
        self.page_count = 0;
        self.handle_count = 0;
    }

    /// `t`'s own processor time.
    pub fn time(&self) -> Result<u64, Why> {
        match facts_of(first::SELF) {
            Ok(facts) => Ok(facts.used_nanoseconds),
            Err(refusal) => fail!("t's read-unit on itself was refused {}", refusal.name()),
        }
    }

    /// Whether a unit `t` created has ended: its handle answers `ended`, or `t`'s list of the
    /// units it created that have not ended no longer holds its id.
    pub fn ended(&self, handle: u64, id: Option<u64>) -> bool {
        if let Err(Refusal::Ended) = facts_of(handle) {
            return true;
        }
        let Some(id) = id else { return false };
        let mut list = [0u64; 64];
        match read_unit(first::SELF, &mut list) {
            Ok(facts) => !list[..(facts.created as usize).min(list.len())].contains(&id),
            Err(_) => false,
        }
    }

    /// Runs until `seen` holds, or until `t` has used `nanoseconds` of processor time.
    /// Says whether `seen` held. `t` does not yield: the others run on their own share.
    pub fn wait(&self, nanoseconds: u64, mut seen: impl FnMut() -> bool) -> Result<bool, Why> {
        let start = self.time()?;
        let mut last = start;
        let mut unchanged = 0u64;
        loop {
            if seen() {
                return Ok(true);
            }
            let now = self.time()?;
            if now.wrapping_sub(start) >= nanoseconds {
                return Ok(false);
            }
            if now == last {
                unchanged += 1;
                if unchanged > 20_000_000 {
                    fail!("t's used processor time stays at {now} ns while it runs");
                }
            } else {
                last = now;
                unchanged = 0;
            }
        }
    }

    /// Runs until the kernel says that one of the unit's threads waits in a `call` or a
    /// `receive` (`UnitFacts::waiting`), or `otherwise` holds, or `START_WAIT` of `t`'s running
    /// has passed. Says whether a thread waits.
    pub fn waiting(&self, handle: u64, mut otherwise: impl FnMut() -> bool) -> Result<bool, Why> {
        let mut waits = false;
        self.wait(START_WAIT, || {
            waits = matches!(facts_of(handle), Ok(facts) if facts.waiting > 0);
            waits || otherwise()
        })?;
        Ok(waits)
    }

    /// Waits for every page's unit to reach `stage`.
    pub fn started(&self, pages: &[(&str, Page)], stage: u64) -> Outcome {
        let all = self.wait(START_WAIT, || pages.iter().all(|(_, page)| page.get(slot::STAGE) >= stage))?;
        if !all {
            for (name, page) in pages {
                if page.get(slot::STAGE) < stage {
                    fail!(
                        "{name} did not reach stage {stage} within {} ms of t's running: stage {}, results {} {} {}",
                        START_WAIT / 1_000_000,
                        page.get(slot::STAGE),
                        status_name(page.result(0)),
                        status_name(page.result(1)),
                        status_name(page.result(2))
                    );
                }
            }
        }
        Ok(())
    }

    /// Waits for every page's count to move, twice: its unit counts.
    pub fn counting(&self, pages: &[(&str, Page)]) -> Outcome {
        for _ in 0..2 {
            let mut before = [0u64; 4];
            for (n, (_, page)) in pages.iter().enumerate() {
                before[n] = page.get(slot::COUNT);
            }
            let all = self.wait(START_WAIT, || {
                pages.iter().enumerate().all(|(n, (_, page))| page.get(slot::COUNT) != before[n])
            })?;
            if !all {
                for (n, (name, page)) in pages.iter().enumerate() {
                    if page.get(slot::COUNT) == before[n] {
                        fail!(
                            "{name} does not count: its count stayed {} for {} ms of t's running",
                            before[n],
                            START_WAIT / 1_000_000
                        );
                    }
                }
            }
        }
        Ok(())
    }
}
