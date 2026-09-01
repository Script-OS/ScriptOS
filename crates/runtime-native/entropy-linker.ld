/* ScriptOS Native RV64 entropy-service image.
 *
 * This is the ordinary Native linker contract with no generic writable PT_LOAD. The only writable
 * state is three exact zero-file-byte RW+NX pages exported for the offline Entropy producer:
 * one SystemSecret DRBG state page, one SystemSecret source scratch page and one Ordinary control
 * page. Any stray .data/.bss emission is a build failure.
 */
OUTPUT_ARCH(riscv)
ENTRY(_start)

PROVIDE(__global_pointer$ = 0x800);

PHDRS
{
    text PT_LOAD FLAGS(5);
    rodata PT_LOAD FLAGS(4);
    entropy_state PT_LOAD FLAGS(6);
    entropy_source PT_LOAD FLAGS(6);
    entropy_control PT_LOAD FLAGS(6);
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

    .data : {
        *(.sdata .sdata.*)
        *(.data .data.*)
    } :entropy_control
    ASSERT(SIZEOF(.data) == 0,
           "ScriptOS entropy root must not emit ordinary writable data")

    .bss (NOLOAD) : {
        *(.sbss .sbss.*)
        *(.bss .bss.*)
        *(COMMON)
    } :entropy_control
    ASSERT(SIZEOF(.bss) == 0,
           "ScriptOS entropy root must not emit ordinary writable bss")

    . = ALIGN(4K);
    .scriptos.entropy.state (NOLOAD) : ALIGN(4K) {
        __scriptos_entropy_state_start = ABSOLUTE(.);
        . += 4K;
        . = ALIGN(4K);
        __scriptos_entropy_state_end = ABSOLUTE(.);
    } :entropy_state
    ASSERT(SIZEOF(.scriptos.entropy.state) == 4K,
           "ScriptOS entropy root requires one exact 4KiB DRBG state page")

    . = ALIGN(4K);
    .scriptos.entropy.source (NOLOAD) : ALIGN(4K) {
        __scriptos_entropy_source_scratch_start = ABSOLUTE(.);
        . += 4K;
        . = ALIGN(4K);
        __scriptos_entropy_source_scratch_end = ABSOLUTE(.);
    } :entropy_source
    ASSERT(SIZEOF(.scriptos.entropy.source) == 4K,
           "ScriptOS entropy root requires one exact 4KiB source scratch page")

    . = ALIGN(4K);
    .scriptos.entropy.control (NOLOAD) : ALIGN(4K) {
        __scriptos_entropy_control_start = ABSOLUTE(.);
        . += 4K;
        . = ALIGN(4K);
        __scriptos_entropy_control_end = ABSOLUTE(.);
    } :entropy_control
    ASSERT(SIZEOF(.scriptos.entropy.control) == 4K,
           "ScriptOS entropy root requires one exact 4KiB control page")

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
