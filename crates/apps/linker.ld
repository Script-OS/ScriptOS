/* ScriptOS apps 命令应用链接脚本（Task M1，D52）
 *
 * 统一链接 VA 0x40000000（与全部服务同款；/bin 命令 app 是 D52 第三层
 * ABI「进程启动契约」的可执行体现）。平铺二进制（--oformat=binary）由
 * run.sh 装入 RAM disk 0x8A400000，assembler j_prep 直读提交 store，
 * `run <app>` 时 checkout 物化到 2MiB 区块（RWX）后 process_create。
 *
 * argv 块协议（不变量 ⑤）+ Task Shell-app AD-3 单块布局：pm 在
 * CMD_LAUNCH/CMD_EXEC 之前把 argv 块写入 app 区块 ARGV_OFF = 0x1F000
 * （VA 0x4001F000）。shell 镜像块即数据面：PATH_OFF 0x14000 / DATA_OFF
 * 0x18000 / SHELL_ARGV_OFF 0x1C000 与代码/栈互不重叠。ASSERT 把布局末端
 * 收紧到 < 0x40014000（PATH_OFF）——既有 13 bin 最大布局 ≈0x8000，越界
 * 在链接期失败，不进入运行期。
 */
OUTPUT_ARCH(riscv)
ENTRY(_start)

BASE_ADDRESS = 0x40000000;
/* gp 默认值在镜像基址附近（auipc 可达），同 boot/sos-kernel/sos-services。 */
PROVIDE(__global_pointer$ = BASE_ADDRESS + 0x800);

SECTIONS
{
    . = BASE_ADDRESS;

    .text : {
        *(.text.entry)
        *(.text .text.*)
    }

    /* 平铺应用的代码和只读数据在同一映射里，按输入节的自然对齐紧邻排布。 */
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
        . += 0x4000;            /* 16 KiB 命令栈（M1 命令 app 规模） */
        _stack_top = .;
        _bss_end = .;
    }

    /DISCARD/ : {
        *(.eh_frame)
        *(.debug*)
        *(.comment)
    }
}

/* AD-3 单块布局静态断言：链接布局末端（含栈）必须小于 PATH_OFF
 * 0x14000——与 vfs path 区 [0x14000, 0x18000)、DATA 区、argv 转发区
 * 及自身 argv 块互不重叠。违规在链接期失败。 */
ASSERT(_stack_top < BASE_ADDRESS + 0x14000, "app link layout overlaps shell data plane at VA 0x40014000 (PATH_OFF)")
