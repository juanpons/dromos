// Entry from QEMU's direct kernel loader (the PVH boot protocol), and the way to long mode.
//
// PVH enters at the address the note below gives, in 32-bit protected mode with paging off,
// flat segments, no stack, and the address of the start info (hvm_start_info) in %ebx.
// This file maps the first GiB three times -- one-to-one, at the direct map and at the
// kernel's base -- switches to long mode and calls kernel_entry in the upper half.

    .section .note.Xen, "a", @note
    .balign 4
    .long 4                     // name size, "Xen\0"
    .long 4                     // description size
    .long 18                    // XEN_ELFNOTE_PHYS32_ENTRY
    .asciz "Xen"
    .long pvh_start32

    .section .boot.text, "ax", @progbits
    .code32
    .global pvh_start32
pvh_start32:
    cli
    cld
    movl %ebx, %edi             // the start info, kernel_entry's argument

    // PML4[0] and PML4[256] -> low PDPT, PML4[511] -> high PDPT;
    // low PDPT[0] and high PDPT[510] -> PD; PD[i] -> the i-th 2 MiB page.
    movl $boot_pdpt_low, %eax
    orl $0x3, %eax
    movl %eax, boot_pml4
    movl %eax, boot_pml4 + 256 * 8
    movl $boot_pdpt_high, %eax
    orl $0x3, %eax
    movl %eax, boot_pml4 + 511 * 8
    movl $boot_pd, %eax
    orl $0x3, %eax
    movl %eax, boot_pdpt_low
    movl %eax, boot_pdpt_high + 510 * 8
    xorl %ecx, %ecx
1:
    movl %ecx, %eax
    shll $21, %eax
    orl $0x83, %eax
    movl %eax, boot_pd(,%ecx,8)
    incl %ecx
    cmpl $512, %ecx
    jne 1b

    movl $boot_pml4, %eax
    movl %eax, %cr3

    movl %cr4, %eax
    orl $0x20, %eax             // PAE
    movl %eax, %cr4

    movl $0xC0000080, %ecx      // EFER
    rdmsr
    orl $0x100, %eax            // long mode enable
    wrmsr

    movl %cr0, %eax
    orl $0x80000001, %eax       // paging, protection
    movl %eax, %cr0

    lgdtl boot_gdt_ptr
    ljmpl $0x08, $long_start

    .code64
long_start:
    xorl %eax, %eax
    movw %ax, %ds
    movw %ax, %es
    movw %ax, %ss
    movw %ax, %fs
    movw %ax, %gs
    movabsq $__stack_top, %rsp
    xorl %ebp, %ebp
    movl %edi, %edi             // clear the upper half of the argument
    movabsq $kernel_entry, %rax
    callq *%rax
2:
    hlt
    jmp 2b

    .section .boot.data, "aw", @progbits
    .balign 4096
boot_pml4:
    .fill 4096, 1, 0
boot_pdpt_low:
    .fill 4096, 1, 0
boot_pdpt_high:
    .fill 4096, 1, 0
boot_pd:
    .fill 4096, 1, 0
    .balign 8
boot_gdt:
    .quad 0
    .quad 0x00AF9A000000FFFF    // 0x08: 64-bit code
    .quad 0x00CF92000000FFFF    // 0x10: data
boot_gdt_ptr:
    .word boot_gdt_ptr - boot_gdt - 1
    .long boot_gdt
