/* ScriptOS sos-kernel 链接脚本（VS 微内核，基址 0x85000000，单 2MiB 帧内完成容纳） */
OUTPUT_ARCH(riscv)
ENTRY(_start)

BASE_ADDRESS = 0x85000000;
PROVIDE(__global_pointer$ = BASE_ADDRESS + 0x800);

SECTIONS
{
    . = BASE_ADDRESS;

    .text : {
        *(.text.entry)
        *(.text .text.*)
    }

    . = ALIGN(4K);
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
    .bss : {
        _bss_start = .;
        *(.sbss .sbss.*)
        *(.bss .bss.*)
        . = ALIGN(16);
        . += 0x10000;            /* 64 KiB 启动栈 */
        _stack_top = .;
        _bss_end = .;
    }

    /DISCARD/ : {
        *(.eh_frame)
        *(.debug*)
        *(.comment)
    }
}

ASSERT(_bss_end <= 0x85200000, "kernel image exceeds single 2MiB frame")
