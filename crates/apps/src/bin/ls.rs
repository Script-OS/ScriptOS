//! apps/bin/ls —— Task M2（D52）：`ls [path]` = /bin/ls。
//!
//! vfs 客户端：argv[1] = 绝对路径（shell 在 exec 前把相对路径按 cwd 解析
//! ——命令 cwd 无关；无参时 shell 传 cwd 原样，M1/FS-1 resolve_path 语义）；
//! W 块 = 客户端区块（path @ PATH_OFF、ls 结果 @ DATA_OFF）。结果 =
//! newline 分隔名字行（kind 后缀 `/`）+ `ls -> N entries` 行。结构化错误
//! 可见打印（N1 不吞错误）；退出走 apps::cmd exit_protocol（协议退出零
//! 死亡记录）。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("../../entry.S"));

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::cmd::{arg, argc, exit_protocol};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::vfs_protocol::CMD_LS;

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-ls: boot at VA 0x40000000 (M2 /bin command app, D52)\n");
    }
    client::wait_go();
    if argc() == 0 {
        // 防御（shell 对无参 ls 传 cwd——正常不可达）。
        putstr("ls: usage: ls [path]\n");
        exit_protocol();
    }
    let path = match arg(0) {
        Some(p) => p,
        None => {
            putstr("ls: usage: ls [path]\n");
            exit_protocol();
        }
    };
    let (err, len, count) = client::vfs_io(CMD_LS, path, 0);
    if err == 0 {
        client::print_data(len as usize);
        putstr("ls -> ");
        putdec(count as usize);
        putstr(" entries\n");
    } else {
        putstr("ls ");
        putstr(path);
        putstr(" -> ");
        putstr(client::vfs_err_name(err));
        putstr(" (structured, not silent)\n");
    }
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-ls");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
