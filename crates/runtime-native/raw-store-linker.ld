/* ScriptOS Native RV64 persistent raw-store image.
 *
 * The dedicated zero-file-byte RW+NX PT_LOADs are two exact one-page owner-local block buffers.
 * The existing Secret scratch load ends with the compiled ObjectPut staging range.
 * Its exact bounds are empty in C3, 256 pages in C4 and 576 in M1; the producer checks that contract.
 */
OUTPUT_ARCH(riscv)
ENTRY(_start)

PROVIDE(__global_pointer$ = 0x800);

PHDRS
{
    text PT_LOAD FLAGS(5);
    rodata PT_LOAD FLAGS(4);
    data PT_LOAD FLAGS(6);
    raw_read PT_LOAD FLAGS(6);
    raw_write PT_LOAD FLAGS(6);
    raw_scratch PT_LOAD FLAGS(6);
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
        KEEP(*(.scriptos.raw_store.profile))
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
    .scriptos.raw_store.read (NOLOAD) : ALIGN(4K) {
        __scriptos_raw_store_read_buffer_start = ABSOLUTE(.);
        KEEP(*(.scriptos.raw_store.read))
        . = ALIGN(4K);
        __scriptos_raw_store_read_buffer_end = ABSOLUTE(.);
    } :raw_read

    ASSERT(SIZEOF(.scriptos.raw_store.read) == 4K,
           "ScriptOS C3 raw store requires one exact 4KiB block-read buffer")

    . = ALIGN(4K);
    .scriptos.raw_store.write (NOLOAD) : ALIGN(4K) {
        __scriptos_raw_store_write_buffer_start = ABSOLUTE(.);
        KEEP(*(.scriptos.raw_store.write))
        . = ALIGN(4K);
        __scriptos_raw_store_write_buffer_end = ABSOLUTE(.);
    } :raw_write

    ASSERT(SIZEOF(.scriptos.raw_store.write) == 4K,
           "ScriptOS C3 raw store requires one exact 4KiB block-write buffer")

    . = ALIGN(4K);
    .scriptos.raw_store.scratch (NOLOAD) : ALIGN(4K) {
        __scriptos_raw_store_scratch_start = ABSOLUTE(.);
        KEEP(*(.scriptos.raw_store.scratch))
        . = ALIGN(4K);
        __scriptos_raw_store_staging_start = ABSOLUTE(.);
        KEEP(*(.scriptos.raw_store.staging))
        . = ALIGN(4K);
        __scriptos_raw_store_staging_end = ABSOLUTE(.);
        __scriptos_raw_store_scratch_end = ABSOLUTE(.);
    } :raw_scratch

    ASSERT(SIZEOF(.scriptos.raw_store.scratch) >= 4K,
           "ScriptOS raw store requires one page of Secret scratch")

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
