//! The kernel of dromos: stage 1, the kernel's objects.
//!
//! It boots in QEMU, sets the processor up, takes the memory map, and starts the first unit
//! from the image the boot loader handed it (FS-1). From there it only answers: system
//! calls, faults and the timer.

#![no_std]
#![no_main]

// A release of dromos has no test seam (ARCHITECTURE.md, "Test seams").
#[cfg(all(feature = "test-seams", not(debug_assertions)))]
compile_error!("the feature `test-seams` is for test builds: a release build refuses it");

mod arch;
mod cap;
mod elf;
mod ipc;
mod label;
mod mem;
mod object;
mod qemu;
mod sched;
mod serial;
mod syscall;
mod unit;

use abi::right;
use arch::{KERNEL_BASE, PAGE, pvh};
use cap::Object;
use core::panic::PanicInfo;

#[macro_export]
macro_rules! println {
    ($($arg:tt)*) => {{
        use core::fmt::Write as _;
        let _ = writeln!($crate::serial::Serial, $($arg)*);
    }};
}

/// Called by `arch` once in long mode, with the address of PVH's start info.
pub fn main(start_info: u64) -> ! {
    serial::init();
    println!("dromos {} (stage 1)", env!("CARGO_PKG_VERSION"));
    arch::init();

    let info = arch::boot_info(start_info).expect("no start info from the boot loader");
    let mut command_line = [0u8; 256];
    let command_line = info.command_line(&mut command_line);
    println!("command line: {command_line}");
    let word = |wanted: &str| command_line.split_ascii_whitespace().any(|word| word == wanted);
    let (test, debug, stay) = (word("dromos.test"), word("dromos.debug"), word("dromos.stay"));
    // In a build with test seams: the kernel's panic then panics once more, when it has
    // written its line, to show that a second panic adds none.
    #[cfg(feature = "test-seams")]
    PANICS_TWICE.set(word("dromos.panic-twice"));

    let image = arch::image();
    let kernel_end = image.end - KERNEL_BASE;
    println!("kernel image: {:#x} to {:#x}, loaded below {kernel_end:#x}", image.text, image.end);
    let (module, module_size) = info.module().expect("no first unit: the boot loader passed no module");
    let mut memory_end = module + module_size;
    let mut ram = 0;
    for region in info.memory().filter(|region| region.is_ram()) {
        ram += region.size;
        memory_end = memory_end.max(region.addr.saturating_add(region.size));
    }
    println!("memory: {} MiB of ram", ram >> 20);
    let regions = info
        .memory()
        .filter(|region| region.is_ram())
        .map(|region| (region.addr, region.addr.saturating_add(region.size)));
    mem::init(regions, &[(0, kernel_end), (module, module + module_size)]);
    let mapped = memory_end.next_multiple_of(2 << 20);
    println!("kernel map of physical memory: {:#x} to {:#x}", arch::DIRECT, arch::DIRECT + mapped);
    // Of that, what is memory and not the kernel's own: no hole, and not the image, which
    // is reached where it runs and nowhere else.
    let reached = |start: u64, end: u64| {
        let in_ram = |region: pvh::Region| region.is_ram() && region.addr <= start && end <= region.addr.saturating_add(region.size);
        start >= kernel_end.next_multiple_of(PAGE) && info.memory().any(in_ram)
    };
    arch::paging::init_kernel(mapped, &reached, &mut mem::alloc_frame);
    mem::all_reachable();

    let mut failed = 0u32;
    let mut check = |name: &str, passed: bool| {
        println!("check {name}: {}", if passed { "passed" } else { "FAILED" });
        failed += u32::from(!passed);
    };
    check("long mode active", arch::long_mode_active());
    check("kernel runs in the upper half", image.text > KERNEL_BASE && (main as *const () as u64) > KERNEL_BASE);
    check("memory map holds ram", mem::available() > 0);
    if failed != 0 {
        panic!("{failed} self-check(s) FAILED");
    }
    println!("dromos: self-checks passed");
    arch::calibrate_clock();

    // After the kernel's own tables: the scheduler notes what is free before any unit, and
    // the checksum of the kernel's image under its final mappings.
    sched::configure(test, debug, stay);
    first_unit(module, module_size);
    arch::start_timer();
    arch::leave()
}

/// Starts the one unit the kernel starts itself (FS-1), with a capability for everything
/// there is: the console, itself, the naming of lineage, its own image, and the dropping of
/// any label (FS-44).
fn first_unit(module: u64, size: u64) {
    let count = size.div_ceil(PAGE) as usize;
    let image = mem::Pages::new(count).expect("no memory for the image of the first unit");
    let mut chunk = [0u8; 512];
    let mut done = 0;
    while done < size {
        let length = (size - done).min(chunk.len() as u64) as usize;
        assert!(mem::read_boot_memory(module + done, &mut chunk[..length]) && image.write(done as usize, &chunk[..length]));
        done += length as u64;
    }
    let quota = mem::available();
    // It has no label and is cleared for every label (FS-43).
    let labels = label::Set::new(label::LABELS).expect("no memory for the labels of the first unit");
    let lineage = ([0; abi::LINEAGE_BYTES], 0);
    let refused = |refusal: abi::Refusal| -> ! { panic!("the image of the first unit was refused: {}", refusal.name()) };
    let unit = unit::create(None, quota, 100, lineage, labels, label::Clearance::Every, None).unwrap_or_else(|refusal| refused(refusal));
    // No timer runs yet, so nothing interrupts the steps the loading is done in.
    let entry = match unit::load(&unit, &image) {
        Ok(entry) => entry,
        Err(syscall::Stop::Refused(refusal)) => refused(refusal),
        Err(syscall::Stop::Again) => panic!("the loading of the first unit was interrupted"),
    };
    unit::start_thread(&unit, entry, abi::STACK_TOP, abi::first::COUNT).unwrap_or_else(|refusal| refused(refusal));
    unit.building.set(false);

    // Its image, as a memory object of its own, from which it can create further units.
    let copy = object::create_memory(&unit).expect("no memory for the image of the first unit");
    if let object::Kind::Memory(pages) = &copy.kind {
        let mut page = [0u8; PAGE as usize];
        for index in 0..count {
            object::grow(&unit, &copy).expect("no memory for the image of the first unit");
            let pages = pages.borrow();
            assert!(image.read(index * PAGE as usize, &mut page));
            assert!(pages.as_ref().is_some_and(|pages| pages.write(index * PAGE as usize, &page)));
        }
    }
    let capabilities = [
        (Object::Console, right::WRITE),
        (Object::Unit(unit.clone()), right::READ | right::CREATE),
        (Object::NameLineage, 0),
        (Object::Obj(copy), right::READ | right::MAP),
        (Object::Declassify(None), 0),
    ];
    for (object, rights) in capabilities {
        unit.table.insert(&unit, object, rights, None).expect("no room for the capabilities of the first unit");
    }
    println!("dromos: first unit started, {} MiB", quota * PAGE >> 20);
}

/// Set by the first panic: a second says nothing more and stops. A second can come from the
/// panic's own work, or from a non-maskable interrupt or a machine check that wakes the
/// halted processor (after a panic that was itself a non-maskable interrupt the processor
/// takes no further one).
static PANICKED: arch::Single<core::cell::Cell<bool>> = arch::Single::new(core::cell::Cell::new(false));

/// The kernel cannot go on (FS-49): it says so in one line and runs nothing again. It is
/// entered with interrupts off, as all of the kernel runs but where it idles, and `halt`
/// turns them off before every stop. The line carries what the kernel's own code says and
/// numbers, never bytes a unit chose (FS-48). Under QEMU with the exit device, which a test
/// run has, the machine then exits with the failure code.
#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    if !PANICKED.replace(true) {
        // One line: what failed, then where in the kernel's source.
        match info.location() {
            Some(location) => println!("dromos: panic: {}, at {location}", info.message()),
            None => println!("dromos: panic: {}", info.message()),
        }
        #[cfg(feature = "test-seams")]
        if PANICS_TWICE.get() {
            panic!("a panic inside the panic");
        }
    }
    qemu::exit(false);
    arch::halt()
}

/// Set by the word `dromos.panic-twice` on the command line of a build with test seams.
#[cfg(feature = "test-seams")]
static PANICS_TWICE: arch::Single<core::cell::Cell<bool>> = arch::Single::new(core::cell::Cell::new(false));
