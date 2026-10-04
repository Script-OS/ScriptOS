//! apps/bin/echo —— Task M1（D52）argv ABI 命令 app：`run echo <args...>`
//! 与 **Task M2（D52）`/bin/echo`**（命令族第一个成员，双路径同一二进制）。
//!
//! 运行形态（D52 第三层 ABI 的可执行体现）：no_std 命令 app——entry.S
//! + 统一链接 VA 0x40000000（apps/linker.ld：stack/bss 0x40010000 以下 +
//! ASSERT 布局末端 < ARGV_OFF 0x1F000）。**M1 路径**：平铺镜像由 run.sh
//! 装入 RAM disk 0x8A400000，assembler j_prep 直读提交 store（echo 包
//! 内容 revision），`run echo` 时 launch 把内容 checkout 物化到空闲 MM
//! 区块（RWX）并 process_create(VA 0x40000000)——HELLO 同款「运行期从
//! 存储装载程序」链。**M2 / BIN-LORE 路径**：同一镜像在 FAT `/bin/echo`，
//! pm READ `/disk/bin/echo` → WRITE lorefs `/bin/echo`，
//! `echo hi` 时 shell 经 vfs STAT → pm CMD_EXEC（vfs READ 物化 → 镜像块
//! + W 块 → process_create → GO）——两路径统一以 apps::client::wait_go()
//! 起始（M1 路径的 GO 由 pm 在 launch 后补发，W 块 HPA=0——echo 不用 W）。
//!
//! 行为：经 apps::cmd 解析 app 块 argv（pm 在 CMD_LAUNCH/CMD_EXEC 前经
//! 共享块数据面写入——shell 块 → pm → app 块，禁止 IPC 消息流冒充）：
//! - 零 argv → `echo: argc=0` 行（run.sh NORMAL 负向判定）；
//! - 有 argv → `echo: argc=N argv[1]=.. argv[2]=..`——**逐字节回显 argv**，
//!   禁止硬编码（判定证据行由 argv 产生）。
//! 之后走 pm 退出协议（exit_request → 批准 → 内核 exit——协议退出零死亡
//! 记录，F1b 死亡计数不回归）。
//!
//! 双目标形态：riscv64 = no_std + no_main + entry.S（真身）；host =
//! std + `fn main(){}` 桩（`cargo test -p apps` 的 bin harness 0 测试——
//! argv 解析语义由 tests/cmd_tests.rs 以可参数化 VA + 假块验证）。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("../../entry.S"));

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::client::{out_dec, out_str};
#[cfg(target_arch = "riscv64")]
use apps::cmd::{arg, argc, exit_protocol};
#[cfg(target_arch = "riscv64")]
use sos_services::console::putstr;
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;

/// 命令入口（entry.S 清 bss 后调用；不返回）。
/// Task N1：协议步骤行（boot）包 `if !quiet()` gate——NORMAL 下 `run echo`
/// 全程 = 命令回显 + echo 输出 + 提示符（app 输出不得 gate）。
#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-echo: boot at VA 0x40000000 (M1 argv ABI command app + M2 /bin command, D52)\n");
    }
    // Task M2（D52）：等 pm 的 GO（M1 汇编器 launch 路径由 pm 在 launch
    // 后补发、W 块 HPA=0；/bin 路径携带 W 块 HPA——echo 不用 W 块）。
    let _w = client::wait_go();
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let n = unsafe { argc() };
    if n == 0 {
        // 零 argv：结构化 argc=0 行（run.sh NORMAL 负向判定「run echo」）。
        out_str("echo: argc=0\n");
    } else {
        out_str("echo: argc=");
        out_dec(n);
        let mut i = 0usize;
        while i < n {
            out_str(" argv[");
            out_dec(i + 1);
            out_str("]=");
            // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
            match unsafe { arg(i) } {
                Some(s) => out_str(s),
                None => out_str("<bad>"),
            }
            i += 1;
        }
        out_str("\n");
    }
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-echo");

/// host 构建桩：仅使 bin 目标可链接（cargo test -p apps 的 bin harness）。
#[cfg(not(target_arch = "riscv64"))]
fn main() {}
