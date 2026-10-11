/* ScriptOS Native RV64 Package Store root image.
 *
 * The package image owns separate zero-file-byte 64KiB RW+NX windows for Raw
 * reads and MM Source construction. Ordinary wired .data/.bss hold RecoveredJournal
 * and allocator control metadata. Catalog payload is reserved/committed through
 * SYSTEM MM for its actual machine-bound byte length before Package Ready.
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
    source PT_LOAD FLAGS(6);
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
        KEEP(*(.scriptos.raw_store.profile))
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
    .scriptos.package.read (NOLOAD) : ALIGN(4K) {
        __scriptos_package_read_buffer_start = ABSOLUTE(.);
        . += 64K;
        . = ALIGN(4K);
        __scriptos_package_read_buffer_end = ABSOLUTE(.);
    } :raw_read

    ASSERT(SIZEOF(.scriptos.package.read) == 64K,
           "ScriptOS package requires one exact 64KiB raw-read buffer")

    . = ALIGN(4K);
    .scriptos.package.source (NOLOAD) : ALIGN(4K) {
        __scriptos_package_source_buffer_start = ABSOLUTE(.);
        . += 64K;
        __scriptos_package_source_buffer_end = ABSOLUTE(.);
    } :source

    ASSERT(SIZEOF(.scriptos.package.source) == 64K,
           "ScriptOS package requires one exact 64KiB MM source buffer")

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
