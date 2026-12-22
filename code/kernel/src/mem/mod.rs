//! Physical memory, and the three things the kernel builds from it: a frame, a kernel object
//! in a page of its own (`Rc`), and a run of pages for a unit (`Pages`).
//!
//! There is no kernel heap: every page is taken for one unit, by the caller, who charges it
//! to that unit's account first (FS-30). With `arch`, the only place the kernel says
//! `unsafe` (FS-61).

use crate::arch::{BOOT_MAPPED, DIRECT, PAGE, Single};
use core::cell::Cell;
use core::ops::Deref;
use core::ptr::NonNull;

const REGIONS: usize = 32;

struct Frames {
    /// Memory never handed out yet: start and end of each region.
    unused: [Cell<(u64, u64)>; REGIONS],
    /// The first of the frames given back, each holding the address of the next.
    free: Cell<u64>,
    available: Cell<u64>,
    /// Below this, a frame can be reached through the direct map.
    reachable: Cell<u64>,
}

static FRAMES: Single<Frames> = Single::new(Frames {
    unused: [const { Cell::new((0, 0)) }; REGIONS],
    free: Cell::new(0),
    available: Cell::new(0),
    reachable: Cell::new(BOOT_MAPPED),
});

fn page(frame: u64) -> *mut u8 {
    (DIRECT + frame) as *mut u8
}

fn add(start: u64, end: u64, reserved: &[(u64, u64)]) {
    if start >= end {
        return;
    }
    if let Some((index, &(from, to))) = reserved.iter().enumerate().find(|(_, r)| r.0 < end && start < r.1) {
        add(start, from.max(start), &reserved[index + 1..]);
        add(to.min(end), end, &reserved[index + 1..]);
        return;
    }
    if let Some(slot) = FRAMES.unused.iter().find(|slot| slot.get().0 == slot.get().1) {
        slot.set((start, end));
        FRAMES.available.set(FRAMES.available.get() + (end - start) / PAGE);
    }
}

/// Takes the memory map's RAM, less what is `reserved`: ranges of physical addresses, which
/// are widened to whole pages.
pub fn init(ram: impl Iterator<Item = (u64, u64)>, reserved: &[(u64, u64)]) {
    let mut whole = [(0u64, 0u64); 8];
    assert!(reserved.len() <= whole.len());
    for (slot, range) in whole.iter_mut().zip(reserved) {
        *slot = (range.0 & !(PAGE - 1), range.1.next_multiple_of(PAGE));
    }
    for (start, end) in ram {
        add(start.next_multiple_of(PAGE), end & !(PAGE - 1), &whole[..reserved.len()]);
    }
}

/// Called once the kernel's own tables map all memory.
pub fn all_reachable() {
    FRAMES.reachable.set(u64::MAX);
}

pub fn available() -> u64 {
    FRAMES.available.get()
}

/// A frame of zeros, or none when memory is exhausted.
pub fn alloc_frame() -> Option<u64> {
    let frames = &*FRAMES;
    let frame = frames.free.get();
    if frame != 0 {
        // SAFETY: a frame on the free list is owned by the list, mapped at the direct map,
        // and holds the next frame's address in its first word and zeros after it.
        unsafe {
            let link = page(frame).cast::<u64>();
            frames.free.set(link.read());
            link.write(0);
        }
        frames.available.set(frames.available.get() - 1);
        return Some(frame);
    }
    for region in &frames.unused {
        let (start, end) = region.get();
        if start < end {
            assert!(start + PAGE <= frames.reachable.get(), "memory beyond what is mapped yet");
            region.set((start + PAGE, end));
            // SAFETY: the frame is RAM by the memory map, outside everything reserved, never
            // handed out before, and reachable through the direct map (asserted).
            unsafe { page(start).write_bytes(0, PAGE as usize) };
            frames.available.set(frames.available.get() - 1);
            return Some(start);
        }
    }
    None
}

/// Takes a frame back, and zeroes it (FS-18).
pub fn free_frame(frame: u64) {
    assert!(frame != 0 && frame % PAGE == 0);
    // SAFETY: the caller owned the frame, which came from `alloc_frame`, and gives it up
    // here; nothing else refers to it.
    unsafe {
        page(frame).write_bytes(0, PAGE as usize);
        page(frame).cast::<u64>().write(FRAMES.free.get());
    }
    FRAMES.free.set(frame);
    FRAMES.available.set(FRAMES.available.get() + 1);
}

/// Bytes of physical memory the boot loader filled, such as the first unit's image. False
/// when the range is not inside what is mapped.
pub fn read_boot_memory(address: u64, buffer: &mut [u8]) -> bool {
    let Some(end) = address.checked_add(buffer.len() as u64) else { return false };
    if end > FRAMES.reachable.get().min(1 << 46) {
        return false;
    }
    // SAFETY: the range is mapped at the direct map; it is memory the loader wrote and the
    // frame allocator was told to leave alone, and reading it as bytes is always valid.
    unsafe { core::ptr::copy_nonoverlapping(page(address), buffer.as_mut_ptr(), buffer.len()) };
    true
}

/// A kernel object in a page of its own, counted: the page is freed when the last `Rc` to it
/// is dropped. The objects hold `Cell`s and `RefCell`s, so a shared reference is all there is.
pub struct Rc<T> {
    at: NonNull<Counted<T>>,
}

#[repr(C)]
struct Counted<T> {
    count: Cell<usize>,
    value: T,
}

impl<T> Rc<T> {
    /// None when memory is exhausted. The caller has charged one page.
    pub fn new(value: T) -> Option<Rc<T>> {
        const { assert!(size_of::<Counted<T>>() <= PAGE as usize && align_of::<Counted<T>>() <= PAGE as usize) };
        let at = page(alloc_frame()?).cast::<Counted<T>>();
        // SAFETY: the frame is new, a page long and page-aligned, which the assertion above
        // shows is enough for the value.
        unsafe { at.write(Counted { count: Cell::new(1), value }) };
        NonNull::new(at).map(|at| Rc { at })
    }

    fn counted(&self) -> &Counted<T> {
        // SAFETY: the page lives while any `Rc` to it does, and `self` is one.
        unsafe { self.at.as_ref() }
    }

    pub fn same(&self, other: &Rc<T>) -> bool {
        self.at == other.at
    }
}

impl<T> Clone for Rc<T> {
    fn clone(&self) -> Rc<T> {
        let count = &self.counted().count;
        count.set(count.get() + 1);
        Rc { at: self.at }
    }
}

impl<T> Deref for Rc<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.counted().value
    }
}

impl<T> Drop for Rc<T> {
    fn drop(&mut self) {
        let count = &self.counted().count;
        count.set(count.get() - 1);
        if count.get() == 0 {
            // SAFETY: this was the last `Rc`, so nothing refers to the value or the page.
            unsafe { self.at.as_ptr().drop_in_place() };
            free_frame(self.at.as_ptr() as u64 - DIRECT);
        }
    }
}

/// A run of zeroed pages for a unit: a memory object's, or a segment of an image. A page of
/// up to 512 index pages, each naming up to 512 pages. It grows and shrinks by one page at a
/// time, at its end, so that making and freeing a long one is done in steps (FS-56).
pub struct Pages {
    directory: u64,
    count: usize,
}

impl Pages {
    pub const MOST: usize = 512 * 512;

    /// The pages the kernel needs to keep `count` pages, besides them.
    pub fn overhead(count: usize) -> usize {
        1 + count.div_ceil(512)
    }

    /// A run of no pages yet. None when memory is exhausted. The caller has charged one page.
    pub fn empty() -> Option<Pages> {
        Some(Pages { directory: alloc_frame()?, count: 0 })
    }

    /// How many frames the next `push` takes: the page, and an index page when the last is full.
    pub fn next_cost(&self) -> u64 {
        if self.count % 512 == 0 { 2 } else { 1 }
    }

    /// One page more, at the end. False, with nothing taken, when memory is exhausted or it
    /// has `MOST`. The caller has charged `next_cost` pages.
    pub fn push(&mut self) -> bool {
        let index = self.count;
        if index >= Self::MOST {
            return false;
        }
        let Some(frame) = alloc_frame() else { return false };
        // SAFETY: the directory and the index pages are frames this value owns, used as
        // arrays of 512 addresses; both indexes are below 512.
        unsafe {
            let directory = page(self.directory).cast::<u64>().add(index / 512);
            if index % 512 == 0 {
                let Some(index_page) = alloc_frame() else {
                    free_frame(frame);
                    return false;
                };
                directory.write(index_page);
            }
            page(directory.read()).cast::<u64>().add(index % 512).write(frame);
        }
        self.count = index + 1;
        true
    }

    /// Gives the last page back, zeroed (FS-18): how many frames that freed, the page and
    /// the index page it was the only one of; 0 when it has no page.
    pub fn pop(&mut self) -> u64 {
        let Some(index) = self.count.checked_sub(1) else { return 0 };
        self.count = index;
        // SAFETY: as in `push`; the entry at `index` is set, and nothing maps the frame any
        // more: whoever shrinks a run has removed the mappings of it.
        unsafe {
            let directory = page(self.directory).cast::<u64>().add(index / 512);
            let entry = page(directory.read()).cast::<u64>().add(index % 512);
            free_frame(entry.read());
            entry.write(0);
            if index % 512 != 0 {
                return 1;
            }
            free_frame(directory.read());
            directory.write(0);
        }
        2
    }

    /// `count` pages at once, where no unit waits: at boot. None when memory is exhausted.
    pub fn new(count: usize) -> Option<Pages> {
        let mut pages = Pages::empty()?;
        while pages.count < count {
            if !pages.push() {
                return None;
            }
        }
        Some(pages)
    }

    pub fn count(&self) -> usize {
        self.count
    }

    /// The frame of one page, for a unit's page table to map.
    pub fn frame(&self, index: usize) -> u64 {
        assert!(index < self.count);
        // SAFETY: as in `new`; the entries below `count` are set.
        unsafe { page(page(self.directory).cast::<u64>().add(index / 512).read()).cast::<u64>().add(index % 512).read() }
    }

    fn copy(&self, offset: usize, buffer: *mut u8, length: usize, write: bool) -> bool {
        if offset.checked_add(length).is_none_or(|end| end > self.count * PAGE as usize) {
            return false;
        }
        let mut done = 0;
        while done < length {
            let at = offset + done;
            let inside = at % PAGE as usize;
            let count = (PAGE as usize - inside).min(length - done);
            // SAFETY: the page is this value's, `inside + count` stays in it, and `buffer`
            // is valid for `length` bytes by the two callers below.
            unsafe {
                let page = page(self.frame(at / PAGE as usize)).add(inside);
                if write {
                    core::ptr::copy_nonoverlapping(buffer.add(done), page, count);
                } else {
                    core::ptr::copy_nonoverlapping(page, buffer.add(done), count);
                }
            }
            done += count;
        }
        true
    }

    /// False when the range is not inside the pages.
    pub fn read(&self, offset: usize, buffer: &mut [u8]) -> bool {
        self.copy(offset, buffer.as_mut_ptr(), buffer.len(), false)
    }

    pub fn write(&self, offset: usize, buffer: &[u8]) -> bool {
        self.copy(offset, buffer.as_ptr().cast_mut(), buffer.len(), true)
    }
}

impl Drop for Pages {
    /// Frees what is left. A long run is shrunk in steps by whoever takes it apart, so that
    /// little is left here.
    fn drop(&mut self) {
        while self.pop() != 0 {}
        free_frame(self.directory);
    }
}
