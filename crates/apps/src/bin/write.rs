//! apps/bin/write —— Task M2（D52）：`write <path> <text>` = /bin/write。
//!
//! vfs 客户端：argv[1] = 绝对路径（shell 在 exec 前解析相对路径）、
//! argv[2..] = 文本（shell 以原始余段单元素传递——文本内空格原样保留；
//! 本侧以空格拼接 argv[2..] 恢复，防御 tokenize 差异）。内容 → W 块
//! DATA_OFF → vfs CMD_WRITE（共享块数据面，禁止 IPC 消息流冒充）。
//! 成功 = `write <path> -> ok (N bytes)`；结构化错误可见（N1 不吞错误）。
//! 退出走 apps::cmd exit_protocol（协议退出零死亡记录）。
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
use sos_services::vfs_protocol::CMD_WRITE;

/// 文本总长上限（vfs FS_CONTENT_MAX 纪律；行输入 ≤ 255B，钳制防御）。
#[cfg(target_arch = "riscv64")]
const TEXT_MAX: usize = 1024;

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-write: boot at VA 0x40000000 (M2 /bin command app, D52)\n");
    }
    client::wait_go();
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    if unsafe { argc() } == 0 {
        putstr("write: usage: write <path> <text>\n");
        exit_protocol();
    }
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let path = match unsafe { arg(0) } {
        Some(p) => p,
        None => {
            putstr("write: usage: write <path> <text>\n");
            exit_protocol();
        }
    };
    // 文本 = argv[2..] 空格拼接（shell 传原始余段单元素，防御性兼容）。
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let n = unsafe { argc() };
    let mut text_len = 0usize;
    let mut data = [0u8; TEXT_MAX];
    let mut i = 1usize;
    while i < n {
        // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
        if let Some(s) = unsafe { arg(i) } {
            if i > 1 && text_len < TEXT_MAX {
                data[text_len] = b' ';
                text_len += 1;
            }
            for b in s.bytes() {
                if text_len >= TEXT_MAX {
                    break;
                }
                data[text_len] = b;
                text_len += 1;
            }
        }
        i += 1;
    }
    client::put_data(&data[..text_len]);
    let (err, len, _) = client::vfs_io(CMD_WRITE, path, text_len as u32);
    if err == 0 {
        putstr("write ");
        putstr(path);
        putstr(" -> ok (");
        putdec(len as usize);
        putstr(" bytes)\n");
    } else {
        putstr("write ");
        putstr(path);
        putstr(" -> ");
        putstr(client::vfs_err_name(err));
        putstr(" (structured, not silent)\n");
    }
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-write");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
