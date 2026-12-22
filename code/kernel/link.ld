/* The kernel's image. It is loaded at 1 MiB and runs in the upper half: every section but
   `.boot` has its address KERNEL_BASE above where it is loaded. `.boot` holds the PVH note,
   the 32-bit entry and the first page tables, and is used only until the kernel has built
   its own tables. */

ENTRY(pvh_start32)

KERNEL_BASE = 0xFFFFFFFF80000000;

PHDRS
{
    boot   PT_LOAD FLAGS(7);
    text   PT_LOAD FLAGS(5);
    rodata PT_LOAD FLAGS(4);
    data   PT_LOAD FLAGS(6);
    note   PT_NOTE FLAGS(4);
}

SECTIONS
{
    . = 1M;
    .boot : {
        *(.boot.text)
        . = ALIGN(4K);
        *(.boot.data)
    } :boot
    .note.Xen : { KEEP(*(.note.Xen)) } :boot :note

    . = ALIGN(4K);
    . += KERNEL_BASE;
    __text_start = .;
    .text : AT(ADDR(.text) - KERNEL_BASE) { *(.text .text.*) } :text

    . = ALIGN(4K);
    __rodata_start = .;
    .rodata : AT(ADDR(.rodata) - KERNEL_BASE) { *(.rodata .rodata.*) } :rodata

    . = ALIGN(4K);
    __data_start = .;
    .data : AT(ADDR(.data) - KERNEL_BASE) { *(.data .data.*) *(.got .got.*) } :data
    .bss : AT(ADDR(.bss) - KERNEL_BASE) {
        *(.bss .bss.*)
        *(COMMON)
    } :data

    /* The kernel's one stack, with a page below it that is never mapped (FS-59). */
    . = ALIGN(4K);
    __data_end = .;
    . += 4K;
    __stack_bottom = .;
    .stack (NOLOAD) : AT(ADDR(.stack) - KERNEL_BASE) { . += 64K; } :data
    __stack_top = .;
    __kernel_end = .;

    /DISCARD/ : {
        *(.eh_frame*)
        *(.comment)
    }
}
