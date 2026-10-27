/* ScriptOS Native RV64 C4 Credential root image.
 *
 * This is the C4 Credential linker contract. The only writable state is one classified state
 * region and two exact zero-file-byte RW+NX transfer pages. Any stray .data/.bss emission is a
 * build failure.
 */
OUTPUT_ARCH(riscv)
ENTRY(_start)

PROVIDE(__global_pointer$ = 0x800);

PHDRS
{
    text PT_LOAD FLAGS(5);
    rodata PT_LOAD FLAGS(4);
    credential_state PT_LOAD FLAGS(6);
    credential_raw_read PT_LOAD FLAGS(6);
    credential_identity_read PT_LOAD FLAGS(6);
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
    .rodata : {
        *(.srodata .srodata.*)
        *(.rodata .rodata.*)
    } :rodata

    . = ALIGN(4K);
    .dynamic : {
        *(.dynamic)
        . = ALIGN(4K);
    } :credential_state :relro :dynamic

    .data : {
        *(.sdata .sdata.*)
        *(.data .data.*)
    } :credential_identity_read
    ASSERT(SIZEOF(.data) == 0,
           "ScriptOS Credential root must not emit ordinary writable data")

    .bss (NOLOAD) : {
        *(.sbss .sbss.*)
        *(.bss .bss.*)
        *(COMMON)
    } :credential_identity_read
    ASSERT(SIZEOF(.bss) == 0,
           "ScriptOS Credential root must not emit ordinary writable bss")

    . = ALIGN(4K);
    .scriptos.credential.state (NOLOAD) : ALIGN(4K) {
        __scriptos_credential_state_start = ABSOLUTE(.);
        . += 96K;
        . = ALIGN(4K);
        __scriptos_credential_state_end = ABSOLUTE(.);
    } :credential_state
    ASSERT(SIZEOF(.scriptos.credential.state) == 96K,
           "ScriptOS Credential root requires an exact 96KiB state region")

    . = ALIGN(4K);
    .scriptos.credential.raw_read (NOLOAD) : ALIGN(4K) {
        __scriptos_credential_raw_read_start = ABSOLUTE(.);
        . += 4K;
        . = ALIGN(4K);
        __scriptos_credential_raw_read_end = ABSOLUTE(.);
    } :credential_raw_read
    ASSERT(SIZEOF(.scriptos.credential.raw_read) == 4K,
           "ScriptOS Credential root requires one exact raw-read page")

    . = ALIGN(4K);
    .scriptos.credential.identity_read (NOLOAD) : ALIGN(4K) {
        __scriptos_credential_identity_read_start = ABSOLUTE(.);
        . += 4K;
        . = ALIGN(4K);
        __scriptos_credential_identity_read_end = ABSOLUTE(.);
    } :credential_identity_read
    ASSERT(SIZEOF(.scriptos.credential.identity_read) == 4K,
           "ScriptOS Credential root requires one exact Identity-read page")

    . = ALIGN(4K);
    __scriptos_native_image_end = .;

    .riscv.attributes 0 : { *(.riscv.attributes) }

    /DISCARD/ : {
        *(.eh_frame)
        *(.eh_frame_hdr)
        *(.debug*)
        *(.comment)
    }
}
