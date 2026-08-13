/* ScriptOS sos-services 链接脚本（Task D1，D33）
 *
 * 统一链接 VA 0x40000000：所有服务/测试进程各自独立 Sv39 根（E5），
 * 全区同 VA 合法。平铺二进制（--oformat=binary）由 QEMU -device loader
 * 装入固定 HPA，内核经 process_create 把 VA 0x40000000 映射过去。
 * .text.entry（_start）置于最前 = 镜像首字节即进入点。
 */
OUTPUT_ARCH(riscv)
ENTRY(_start)

BASE_ADDRESS = 0x40000000;
/* gp 默认值在镜像基址附近（auipc 可达），同 boot/sos-kernel 做法。 */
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
        . += 0x10000;            /* 64 KiB 服务栈 */
        _stack_top = .;
        _bss_end = .;
    }

    /DISCARD/ : {
        *(.eh_frame)
        *(.debug*)
        *(.comment)
    }
}
