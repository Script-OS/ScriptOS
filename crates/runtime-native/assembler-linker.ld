/* ScriptOS Native RV64 bootstrap assembler root image.
 *
 * Zero-file-byte RW+NX Ordinary windows: two pages for Package DescribeCatalog,
 * one page for Identity DescribeRecovery, and one page for domain-4 raw transfer.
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
    identity_read PT_LOAD FLAGS(6);
    raw_read PT_LOAD FLAGS(6);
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
        . += 8K;
        . = ALIGN(4K);
        __scriptos_assembler_catalog_read_end = ABSOLUTE(.);
    } :catalog_read

    ASSERT(SIZEOF(.scriptos.assembler.catalog) == 8K,
           "ScriptOS assembler requires two exact 4KiB catalog window pages")

    . = ALIGN(4K);
    .scriptos.assembler.identity (NOLOAD) : ALIGN(4K) {
        __scriptos_assembler_identity_read_start = ABSOLUTE(.);
        . += 4K;
        . = ALIGN(4K);
        __scriptos_assembler_identity_read_end = ABSOLUTE(.);
    } :identity_read

    ASSERT(SIZEOF(.scriptos.assembler.identity) == 4K,
           "ScriptOS assembler requires one exact 4KiB Identity window")

    . = ALIGN(4K);
    .scriptos.assembler.raw (NOLOAD) : ALIGN(4K) {
        __scriptos_assembler_raw_read_start = ABSOLUTE(.);
        . += 4K;
        . = ALIGN(4K);
        __scriptos_assembler_raw_read_end = ABSOLUTE(.);
    } :raw_read

    ASSERT(SIZEOF(.scriptos.assembler.raw) == 4K,
           "ScriptOS assembler requires one exact 4KiB domain-4 raw window")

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
