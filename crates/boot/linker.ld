/* ScriptOS boot 链接脚本（Task A）
 *
 * 链接地址 0x80200000，与 rustsbi-qemu 固件的 supervisor 入口（SUPERVISOR_ENTRY）一致。
 * .text.entry（_start）置于最前，保证固件 mret 后执行的第一条指令即我们的进入点。
 */
OUTPUT_ARCH(riscv)
ENTRY(_start)

BASE_ADDRESS = 0x80200000;
/* rust-lld 在无 sdata/sbss 时会把 __global_pointer$ 默认在 0x800，超出 auipc 范围；
   显式提供在镜像基址附近（auipc 可达且 addi 偏移合法）。 */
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
        _stack_bottom = .;
        . += 0x20000;            /* 128 KiB 启动栈（hart 0） */
        _stack_top = .;
        /* S2-1：HSM 拉起的 hart 栈（含 boot hart≠0 时的 hart 0）。
           每 hart 64 KiB × 4（-smp 4 全核对称无绑定调度预留）。 */
        . += 0x10000 * 4;
        _stack_secondary_end = .;
        _bss_end = .;
    }

    /DISCARD/ : {
        *(.eh_frame)
        *(.debug*)
        *(.comment)
    }
}
