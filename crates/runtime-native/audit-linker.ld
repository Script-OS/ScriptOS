/* ScriptOS Native RV64 Audit collector image. */
OUTPUT_ARCH(riscv)
ENTRY(_start)

PROVIDE(__global_pointer$ = 0x800);

PHDRS
{
    text PT_LOAD FLAGS(5);
    rodata PT_LOAD FLAGS(4);
    audit_spool PT_LOAD FLAGS(6);
    dynamic PT_DYNAMIC FLAGS(4);
    stack PT_GNU_STACK FLAGS(6);
}

SECTIONS
{
    . = 0;
    .text : ALIGN(4K) {
        KEEP(*(.text.scriptos_native_entry))
        *(.text .text.*)
    } :text

    . = ALIGN(4K);
    .dynsym : { *(.dynsym) } :rodata
    .gnu.hash : { *(.gnu.hash) } :rodata
    .hash : { *(.hash) } :rodata
    .dynamic : { *(.dynamic) } :rodata :dynamic
    .dynstr : { *(.dynstr) } :rodata
    .rela.dyn : { *(.rela.dyn) } :rodata
    .rodata : { *(.srodata .srodata.*) *(.rodata .rodata.*) } :rodata

    .data : { *(.sdata .sdata.*) *(.data .data.*) } :audit_spool
    ASSERT(SIZEOF(.data) == 0, "ScriptOS Audit root must not emit writable data")
    .bss (NOLOAD) : { *(.sbss .sbss.*) *(.bss .bss.*) *(COMMON) } :audit_spool
    ASSERT(SIZEOF(.bss) == 0, "ScriptOS Audit root must not emit writable bss")

    . = ALIGN(4K);
    .scriptos.audit.spool (NOLOAD) : ALIGN(4K) {
        __scriptos_audit_spool_start = ABSOLUTE(.);
        . += 1343488;
        __scriptos_audit_spool_end = ABSOLUTE(.);
    } :audit_spool
    ASSERT(SIZEOF(.scriptos.audit.spool) == 1343488,
           "ScriptOS Audit root requires one exact 2048-record spool")

    . = ALIGN(4K);
    __scriptos_native_image_end = .;
    /DISCARD/ : { *(.eh_frame) *(.eh_frame_hdr) *(.debug*) *(.comment) *(.riscv.attributes) }
}
