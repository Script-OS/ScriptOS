//! apps/bin/snapshot —— Task M2（D52）：`snapshot <name>` = /bin/snapshot。
//!
//! vfs 客户端：argv[1] = 分支名（非路径——shell 不解析）；vfs CMD_SNAPSHOT
//! （根挂载分支语义：lore 仓库分支 create + switch，与既有 snapshot 同
//! 源；需 CAP_FS_WRITE——pm 在 exec 时授予）。成功 = `snapshot <name> ->
//! ok (branch created, tip seq N)`；结构化错误可见（N1 不吞错误）。退出
//! 走 apps::cmd exit_protocol（协议退出零死亡记录）。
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
use sos_services::vfs_protocol::CMD_SNAPSHOT;

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-snapshot: boot at VA 0x40000000 (M2 /bin command app, D52)\n");
    }
    client::wait_go();
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    if unsafe { argc() } == 0 {
        putstr("snapshot: usage: snapshot <name>\n");
        exit_protocol();
    }
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let name = match unsafe { arg(0) } {
        Some(n) => n,
        None => {
            putstr("snapshot: usage: snapshot <name>\n");
            exit_protocol();
        }
    };
    let (err, seq, _) = client::vfs_io(CMD_SNAPSHOT, name, 0);
    if err == 0 {
        putstr("snapshot ");
        putstr(name);
        putstr(" -> ok (branch created, tip seq ");
        putdec(seq as usize);
        putstr(")\n");
    } else {
        putstr("snapshot ");
        putstr(name);
        putstr(" -> ");
        putstr(client::vfs_err_name(err));
        putstr(" (structured, not silent)\n");
    }
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-snapshot");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
