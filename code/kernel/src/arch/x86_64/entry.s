// The ways into the kernel and the one way out.
//
// Every entry builds the same frame on the kernel's stack (arch::Frame) and calls trap_entry.
// From a unit, trap_entry does not return: the kernel leaves through `resume`. It returns
// only for an interrupt taken while the kernel idles.

    .section .text
    .code64

    .macro stub n, has_error
    .balign 16
stub_\n:
    .if \has_error == 0
    pushq $0
    .endif
    pushq $\n
    jmp trap_common
    .endm

    .irp n, 0,1,2,3,4,5,6,7,9,15,16,18,19,20,22,23,24,25,26,27,28,31,32,33,34,35,36,37,38,39,40,41,42,43,44,45,46,47
    stub \n, 0
    .endr
    .irp n, 8,10,11,12,13,14,17,21,29,30
    stub \n, 1
    .endr

    .macro push_registers
    pushq %rax
    pushq %rbx
    pushq %rcx
    pushq %rdx
    pushq %rsi
    pushq %rdi
    pushq %rbp
    pushq %r8
    pushq %r9
    pushq %r10
    pushq %r11
    pushq %r12
    pushq %r13
    pushq %r14
    pushq %r15
    .endm

    .macro pop_registers
    popq %r15
    popq %r14
    popq %r13
    popq %r12
    popq %r11
    popq %r10
    popq %r9
    popq %r8
    popq %rbp
    popq %rdi
    popq %rsi
    popq %rdx
    popq %rcx
    popq %rbx
    popq %rax
    .endm

// Every entry clears the alignment-check flag here, an interrupt's, a fault's and a system
// call's alike: a unit can set it, an interrupt or a fault enters with it as the unit left
// it, and with it set SMAP would not hold (FS-53). A system call's entry has it cleared by
// the processor too, through the mask of flags (SFMASK).
trap_common:
    push_registers
    cld
    clac
    movq %rsp, %rdi
    xorl %ebp, %ebp
    call trap_entry
    pop_registers
    addq $16, %rsp
    iretq

// `syscall` from a unit: the processor has put the return address in %rcx and the flags in
// %r11, cleared the flags SFMASK names, and left the unit's stack in %rsp.
    .global syscall_entry
    .balign 16
syscall_entry:
    movq %rsp, syscall_user_rsp(%rip)
    leaq __stack_top(%rip), %rsp
    pushq $0x1b                         // the unit's stack segment
    pushq syscall_user_rsp(%rip)
    pushq %r11
    pushq $0x23                         // the unit's code segment
    pushq %rcx
    pushq $0
    pushq $256                          // the vector that means "system call"
    jmp trap_common

// resume(frame): leaves the kernel for the thread whose saved frame is at %rdi.
    .global resume
    .balign 16
resume:
    movq %rdi, %rsp
    pop_registers
    addq $16, %rsp
    iretq

    .section .rodata
    .balign 8
    .global trap_stubs
trap_stubs:
    .irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,41,42,43,44,45,46,47
    .quad stub_\n
    .endr

    .section .bss
    .balign 8
syscall_user_rsp:
    .quad 0
