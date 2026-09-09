/* ScriptOS Native RV64 Identity root image.
 *
 * The identity image owns one zero-file-byte RW+NX page for raw identity
 * reads.  The input section is retained so the owner-local page remains a
 * stable linker contract; ordinary .data/.bss remain available for
 * RecoveredHistory and related runtime state.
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
    .scriptos.identity.read (NOLOAD) : ALIGN(4K) {
        __scriptos_identity_read_buffer_start = ABSOLUTE(.);
        KEEP(*(.scriptos.identity.read))
        . = ALIGN(4K);
        __scriptos_identity_read_buffer_end = ABSOLUTE(.);
    } :raw_read

    ASSERT(SIZEOF(.scriptos.identity.read) == 4K,
           "ScriptOS identity requires one exact 4KiB raw-read buffer")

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
