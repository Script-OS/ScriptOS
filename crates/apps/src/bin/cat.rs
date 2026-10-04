//! apps/bin/cat —— Task M2（D52）：`cat <path>` = /bin/cat。
//!
//! vfs 客户端：argv[1] = 绝对路径（shell 在 exec 前解析相对路径——命令
//! cwd 无关）；W 块 = 客户端区块，内容 @ DATA_OFF。成功 = 内容原样打印 +
//! `cat <path> -> N bytes` 行；CapDenied/ENOENT 等结构化可见（N1 不吞
//! 错误）。退出走 apps::cmd exit_protocol（协议退出零死亡记录）。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("../../entry.S"));

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::cmd::{arg, argc, exit_protocol, exit_protocol_status};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::vfs_protocol::{CMD_READ, ERR_CAP_DENIED};

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-cat: boot at VA 0x40000000 (M2 /bin command app, D52)\n");
    }
    client::wait_go();
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    if unsafe { argc() } == 0 {
        putstr("cat: usage: cat <path>\n");
        exit_protocol_status(1);
    }
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let path = match unsafe { arg(0) } {
        Some(p) => p,
        None => {
            putstr("cat: usage: cat <path>\n");
            exit_protocol_status(1);
        }
    };
    let (err, len, _) = client::vfs_io(CMD_READ, path, 0);
    if err == 0 {
        client::print_data(len as usize);
        putstr("\n");
        putstr("cat ");
        putstr(path);
        putstr(" -> ");
        putdec(len as usize);
        putstr(" bytes\n");
        exit_protocol();
    } else if err == ERR_CAP_DENIED {
        putstr("cat ");
        putstr(path);
        putstr(" -> CapDenied (no CAP_FS_READ; D40-3 interception at vfs)\n");
        exit_protocol_status(1);
    } else {
        putstr("cat ");
        putstr(path);
        putstr(" -> ");
        putstr(client::vfs_err_name(err));
        putstr(" (structured, not silent)\n");
        exit_protocol_status(1);
    }
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-cat");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
