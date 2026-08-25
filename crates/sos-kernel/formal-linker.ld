/* ScriptOS formal SoS kernel: ET_DYN, zero-based, position-independent bootstrap image.
 *
 * The offline Native ELF builder is the only consumer of this ELF. It rejects runtime
 * relocations and emits page-complete KernelImageBytes plus KernelBootstrapPlan; HiveBase never
 * parses this file. The bootstrap stack and page-table arena are separate plan mappings.
 */
OUTPUT_ARCH(riscv)
ENTRY(_start)

PROVIDE(__global_pointer$ = 0x800);
SOS_BOOTSTRAP_MIN_STACK_BYTES = 0x10000;

SECTIONS
{
    . = 0;

    .text : ALIGN(4K) {
        KEEP(*(.text.formal_entry))
        *(.text .text.*)
    }

    . = ALIGN(4K);
    .dynsym : { *(.dynsym) }
    .gnu.hash : { *(.gnu.hash) }
    .hash : { *(.hash) }
    .dynamic : { *(.dynamic) }
    .dynstr : { *(.dynstr) }
    .rela.dyn : { *(.rela.dyn) }
    .rodata : {
        *(.srodata .srodata.*)
        *(.rodata .rodata.*)
    }

    . = ALIGN(4K);
    .data : {
        *(.sdata .sdata.*)
        *(.data .data.*)
    }

    . = ALIGN(4K);
    .bss (NOLOAD) : {
        *(.sbss .sbss.*)
        *(.bss .bss.*)
        *(COMMON)
    }

    . = ALIGN(4K);
    __formal_image_end = .;

    /DISCARD/ : {
        *(.eh_frame)
        *(.eh_frame_hdr)
        *(.debug*)
        *(.comment)
        *(.riscv.attributes)
    }
}
