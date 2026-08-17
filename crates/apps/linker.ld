/* ScriptOS apps 命令应用链接脚本（Task M1，D52）
 *
 * 统一链接 VA 0x40000000（与全部服务同款；/bin 命令 app 是 D52 第三层
 * ABI「进程启动契约」的可执行体现）。平铺二进制（--oformat=binary）由
 * run.sh 装入 RAM disk 0x8A400000，assembler j_prep 直读提交 store，
 * `run <app>` 时 checkout 物化到 2MiB 区块（RWX）后 process_create。
 *
 * argv 块协议（不变量 ⑤）：pm 在 CMD_LAUNCH 之前把 argv 块写入 app 区块
 * ARGV_OFF = 0x1F000（VA 0x4001F000）——checkout 只写 [0, len)（len =
 * ECHO_LEN 64KiB），argv 区与 checkout 区不得重叠。本脚本把 .text/
 * .rodata/.data/.bss + 栈全部压在 0x40010000 以下，并以 ASSERT 静态断言
 * 链接布局末端 < 0x4001F000（ARGV_OFF）——布局漂移在链接期失败，不进入
 * 运行期。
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

/* argv 块协议静态断言（不变量 ⑤）：链接布局末端（含栈）必须小于
 * ARGV_OFF 0x1F000——与 checkout 区 [0, len) 及 argv 区 [0x1F000, +1KiB)
 * 三者互不重叠。违规在链接期失败。 */
ASSERT(_stack_top < BASE_ADDRESS + 0x1F000, "app link layout overlaps argv block at VA 0x4001F000 (ARGV_OFF)")
