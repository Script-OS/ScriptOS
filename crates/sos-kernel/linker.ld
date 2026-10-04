/* ScriptOS sos-kernel 链接脚本（Task C1，D29）
 *
 * 链接地址 0x85000000 = 内核 guest 区域起点（装载地址），内核非 PIC。
 * .text.entry（_start）置于最前，保证 hivebase sret 进入 VS 后执行的第一条
 * 指令即内核入口。镜像由 QEMU -device loader 装入（run.sh）。
 */
OUTPUT_ARCH(riscv)
ENTRY(_start)

BASE_ADDRESS = 0x85000000;
/* gp 默认值在镜像基址附近（auipc 可达），同 boot 做法。 */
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
        . += 0x20000;            /* 128 KiB 内核栈 */
        _stack_top = .;
        _bss_end = .;
    }

    /DISCARD/ : {
        *(.eh_frame)
        *(.debug*)
        *(.comment)
    }
}

/* The first three 2MiB leaves are kernel-only; MM pool starts at 0x85600000. */
ASSERT(_bss_end <= 0x85600000, "kernel image exceeds reserved kernel frames")
