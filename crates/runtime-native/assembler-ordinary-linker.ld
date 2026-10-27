/* ScriptOS SYSTEM M1 assembler: original storage windows plus MM ordinary-input transfer.
 *
 * Zero-file-byte RW+NX Ordinary windows: 64KiB for Package catalog/content reads,
 * and one page for raw transfer.
 * Ordinary .data/.bss remain available. Do not add a 156KiB catalog cache.
 */
OUTPUT_ARCH(riscv)
ENTRY(_start)

PROVIDE(__global_pointer$ = 0x800);

PHDRS
{
    text PT_LOAD FLAGS(5);
    rodata PT_LOAD FLAGS(4);
    data PT_LOAD FLAGS(6);
    catalog_read PT_LOAD FLAGS(6);
    raw_read PT_LOAD FLAGS(6);
    ordinary_read PT_LOAD FLAGS(6);
    terminal_read PT_LOAD FLAGS(6);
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
        KEEP(*(.scriptos.assembler.profile))
        *(.srodata .srodata.*)
        *(.rodata .rodata.*)
    } :rodata

    . = ALIGN(4K);
    .data : {
        *(.sdata .sdata.*)
        *(.data .data.*)
    } :data

    . = ALIGN(4K);
    .bss (NOLOAD) : {
        *(.sbss .sbss.*)
        *(.bss .bss.*)
        *(COMMON)
    } :data

    . = ALIGN(4K);
    .scriptos.assembler.catalog (NOLOAD) : ALIGN(4K) {
        __scriptos_assembler_catalog_read_start = ABSOLUTE(.);
        . += 64K;
        . = ALIGN(4K);
        __scriptos_assembler_catalog_read_end = ABSOLUTE(.);
    } :catalog_read

    ASSERT(SIZEOF(.scriptos.assembler.catalog) == 64K,
           "ScriptOS assembler requires one exact 64KiB Package read window")

    . = ALIGN(4K);
    .scriptos.assembler.raw (NOLOAD) : ALIGN(4K) {
        __scriptos_assembler_raw_read_start = ABSOLUTE(.);
        . += 4K;
        . = ALIGN(4K);
        __scriptos_assembler_raw_read_end = ABSOLUTE(.);
    } :raw_read

    ASSERT(SIZEOF(.scriptos.assembler.raw) == 4K,
           "ScriptOS assembler requires one exact 4KiB workspace raw window")

    . = ALIGN(4K);
    .scriptos.assembler.ordinary (NOLOAD) : ALIGN(4K) {
        __scriptos_assembler_ordinary_read_start = ABSOLUTE(.);
        . += 8K;
        __scriptos_assembler_ordinary_read_end = ABSOLUTE(.);
    } :ordinary_read
    ASSERT(SIZEOF(.scriptos.assembler.ordinary) == 8K,
           "SYSTEM M1 assembler requires one exact 8KiB MM ReadBorrowed window")

    .scriptos.assembler.terminal (NOLOAD) : ALIGN(4K) {
        __scriptos_assembler_terminal_read_start = ABSOLUTE(.);
        . += 4K;
        __scriptos_assembler_terminal_read_end = ABSOLUTE(.);
    } :terminal_read
    ASSERT(SIZEOF(.scriptos.assembler.terminal) == 4K,
           "NORMAL M1 assembler requires one exact 4KiB Terminal Borrow window")

    . = ALIGN(4K);
    __scriptos_native_image_end = .;

    /DISCARD/ : {
        *(.eh_frame)
        *(.eh_frame_hdr)
        *(.debug*)
        *(.comment)
        *(.riscv.attributes)
    }
}
