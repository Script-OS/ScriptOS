/* Ordinary Native shell: canonical startup notes and two endpoint-bound control windows. */
OUTPUT_ARCH(riscv)
ENTRY(_start)
PROVIDE(__global_pointer$ = 0x800);

PHDRS
{
    text PT_LOAD FLAGS(5);
    rodata PT_LOAD FLAGS(4);
    data PT_LOAD FLAGS(6);
    windows PT_LOAD FLAGS(6);
    notes PT_NOTE FLAGS(4);
    relro PT_GNU_RELRO FLAGS(4);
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
    .note.scriptos : {
        KEEP(*(.note.scriptos.abi))
        KEEP(*(.note.scriptos.imports))
    } :rodata :notes
    .dynsym : { *(.dynsym) } :rodata
    .gnu.hash : { *(.gnu.hash) } :rodata
    .hash : { *(.hash) } :rodata
    .dynstr : { *(.dynstr) } :rodata
    .rela.dyn : { *(.rela.dyn) } :rodata
    .rodata : { *(.srodata .srodata.*) *(.rodata .rodata.*) } :rodata

    . = ALIGN(4K);
    .dynamic : {
        *(.dynamic)
        . = ALIGN(4K);
    } :data :relro :dynamic
    .data : { *(.sdata .sdata.*) *(.data .data.*) } :data
    .bss (NOLOAD) : { *(.sbss .sbss.*) *(.bss .bss.*) *(COMMON) } :data

    . = ALIGN(4K);
    .scriptos.shell.windows (NOLOAD) : ALIGN(4K) {
        __scriptos_shell_vfs_buffer_start = ABSOLUTE(.);
        . += 4K;
        __scriptos_shell_environment_buffer_start = ABSOLUTE(.);
        . += 4K;
    } :windows

    .riscv.attributes 0 : { *(.riscv.attributes) }

    . = ALIGN(4K);
    __scriptos_native_image_end = .;
    /DISCARD/ : { *(.eh_frame) *(.eh_frame_hdr) *(.debug*) *(.comment) }
}
