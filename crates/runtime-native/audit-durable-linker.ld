/* ScriptOS Native RV64 SYSTEM Audit durable consumer image. */
OUTPUT_ARCH(riscv)
ENTRY(_start)

PROVIDE(__global_pointer$ = 0x800);

PHDRS
{
    text PT_LOAD FLAGS(5);
    rodata PT_LOAD FLAGS(4);
    audit_spool PT_LOAD FLAGS(6);
    audit_raw PT_LOAD FLAGS(6);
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
    .rodata : {
        KEEP(*(.scriptos.audit.profile))
        *(.srodata .srodata.*)
        *(.rodata .rodata.*)
    } :rodata

    .data : { *(.sdata .sdata.*) *(.data .data.*) } :audit_spool
    ASSERT(SIZEOF(.data) == 0, "ScriptOS Audit root must not emit writable data")
    .bss (NOLOAD) : { *(.sbss .sbss.*) *(.bss .bss.*) *(COMMON) } :audit_spool
    ASSERT(SIZEOF(.bss) == 0, "ScriptOS Audit root must not emit writable bss")

    . = ALIGN(4K);
    .scriptos.audit.spool (NOLOAD) : ALIGN(4K) {
        __scriptos_audit_spool_start = ABSOLUTE(.);
        . += 1347584;
        __scriptos_audit_spool_end = ABSOLUTE(.);
    } :audit_spool
    ASSERT(SIZEOF(.scriptos.audit.spool) == 1347584,
           "ScriptOS Audit root requires 2048 records plus one batch-header page")

    . = ALIGN(4K);
    .scriptos.audit.raw (NOLOAD) : ALIGN(4K) {
        __scriptos_m1_audit_raw_start = ABSOLUTE(.);
        . += 65536;
    } :audit_raw
    ASSERT(SIZEOF(.scriptos.audit.raw) == 65536,
           "SYSTEM Audit requires one exact 16-page RawStore owner window")

    . = ALIGN(4K);
    __scriptos_native_image_end = .;
    /DISCARD/ : { *(.eh_frame) *(.eh_frame_hdr) *(.debug*) *(.comment) *(.riscv.attributes) }
}
