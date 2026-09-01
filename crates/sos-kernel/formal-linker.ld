/* ScriptOS formal SoS kernel: ET_DYN, zero-based, position-independent bootstrap image.
 *
 * The offline Native ELF builder is the only consumer of this ELF. It admits only the sealed
 * R_RISCV_RELATIVE table consumed by the position-independent entry before Rust; HiveBase never
 * parses or applies this file. The bootstrap stack and page-table arena are separate plan
 * mappings.
 */
OUTPUT_ARCH(riscv)
ENTRY(_start)

PROVIDE(__global_pointer$ = 0x800);
SOS_BOOTSTRAP_MIN_STACK_BYTES = 0x10000;

SECTIONS
{
    . = 0;

    .text : ALIGN(4K) {
        HIDDEN(__formal_text_start = .);
        HIDDEN(__formal_image_start = .);
        KEEP(*(.text.formal_entry))
        KEEP(*(.text.formal_trap))
        *(.text .text.*)
        HIDDEN(__formal_text_end = .);
    }
    HIDDEN(__formal_text_bytes = ABSOLUTE(SIZEOF(.text)));

    . = ALIGN(4K);
    .dynsym : { *(.dynsym) }
    .gnu.hash : { *(.gnu.hash) }
    .hash : { *(.hash) }
    .dynamic : { *(.dynamic) }
    .dynstr : { *(.dynstr) }
    .rela.dyn : {
        HIDDEN(__formal_rela_dyn_start = .);
        *(.rela.dyn)
        HIDDEN(__formal_rela_dyn_end = .);
    }
    .rodata : {
        *(.srodata .srodata.*)
        *(.rodata .rodata.*)
    }

    . = ALIGN(4K);
    .got : {
        HIDDEN(__formal_got_start = .);
        *(.got .got.*)
        HIDDEN(__formal_got_end = .);
    }

    . = ALIGN(4K);
    .data : {
        HIDDEN(__formal_data_start = .);
        *(.sdata .sdata.*)
        *(.data .data.*)
        HIDDEN(__formal_data_end = .);
    }

    . = ALIGN(4K);
    .bss (NOLOAD) : {
        *(.sbss .sbss.*)
        *(.bss .bss.*)
        *(COMMON)
        . = ALIGN(4K);
        HIDDEN(__formal_image_end = .);
    }

    /DISCARD/ : {
        *(.eh_frame)
        *(.eh_frame_hdr)
        *(.debug*)
        *(.comment)
        *(.riscv.attributes)
    }
}
