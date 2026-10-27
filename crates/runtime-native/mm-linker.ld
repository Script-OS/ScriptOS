/* ScriptOS MM: controls precede a separate zero-file-byte RW+NX 4MiB BootWired heap. */
OUTPUT_ARCH(riscv)
ENTRY(_start)

PROVIDE(__global_pointer$ = 0x800);

PHDRS
{
    text PT_LOAD FLAGS(5);
    rodata PT_LOAD FLAGS(4);
    data PT_LOAD FLAGS(6);
    heap PT_LOAD FLAGS(6);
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

    . = ALIGN(32K);
    .scriptos.mm.heap (NOLOAD) : ALIGN(32K) {
        __scriptos_mm_heap_start = ABSOLUTE(.);
        . += 4M;
        __scriptos_mm_heap_end = ABSOLUTE(.);
    } :heap
    ASSERT(SIZEOF(.scriptos.mm.heap) == 4M,
           "ScriptOS MM requires one exact 4MiB BootWired heap")
    . = ALIGN(4K);
    __scriptos_native_image_end = .;
    /DISCARD/ : {
        *(.eh_frame) *(.eh_frame_hdr) *(.debug*) *(.comment) *(.riscv.attributes)
    }
}
