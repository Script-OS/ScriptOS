//! apps/bin/run —— Task M2（D52）：`run <app> [args...]` = /bin/run。
//!
//! pm CMD_RUN 透传：argv[1] = app 名（hello/crash/echo）、argv[2..] =
//! args——**转发 argv 写入本进程 W 块 argv 转发区**（FWD_ARGV_VA =
//! offset SHELL_ARGV_OFF 0x1C000，NUL 分隔），CMD_RUN 载荷
//! [4..8]=app tag、[8..12]=argv_len、[12..16]=argv_off、**[16..24]=
//! argv 源 HPA = 本进程 W 块 HPA**（GO 携带）——pm 据此读取（共享块
//! 数据面，禁止 IPC 消息流冒充）。pm 复用本 W 块作被启动 app 的镜像块
//! （区块账 8/8 峰值纪律，见 service_pm handle_run）——**本进程收到
//! CMD_RUN 回复后不得再触碰 W 块**。
//!
//! PM 在双轨程序结束后回复退出状态；旧演示包仍由本包装器等待。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("../../entry.S"));

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::cmd::{arg, argc, exit_protocol_status, launch_target};
#[cfg(target_arch = "riscv64")]
use shared::{Error, Message};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::pm_protocol::PM_PID;
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::shell_protocol::{APP_PATH, APP_WASM, CMD_RUN, SHELL_ARGV_MAX, SHELL_ARGV_OFF};
#[cfg(target_arch = "riscv64")]
use sos_services::syscall;

/// argv 转发区上限（SHELL_ARGV_MAX 同值——行输入 ≤ 255B，防御钳制）。
#[cfg(target_arch = "riscv64")]
const FWD_MAX: usize = SHELL_ARGV_MAX;

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-run: boot at VA 0x40000000 (M2 /bin command app, D52)\n");
    }
    let w_hpa = client::wait_go();
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    if unsafe { argc() } == 0 {
        putstr("run: usage: run <app> [args...]\n");
        exit_protocol_status(1);
    }
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let app = match unsafe { arg(0) } {
        Some(a) => a,
        None => {
            putstr("run: usage: run <app> [args...]\n");
            exit_protocol_status(1);
        }
    };
    let Some((tag, path)) = launch_target(app) else {
        putstr("run: unknown app: ");
        putstr(app);
        putstr(" (known: hello / crash / echo / wasm / net / </vfs/path>)\n");
        exit_protocol_status(127);
    };

    // argv 转发：内置包转发 argv[1..]；VFS 路径目标先写入路径自身 argv[0] 再接 argv[1..]，
    // 供 PM 读取首部魔数透明派发至 RISC-V ELF/PIE 轨或 WASM 轨。
    let n = unsafe { argc() };
    let mut argv_len = 0usize;
    // SAFETY: PM initialized argv before GO; its mapping stays live through the request.
    let args = (1..n).map_while(|i| unsafe { arg(i) });
    for s in path.into_iter().chain(args) {
        if argv_len + s.len() + 1 > FWD_MAX {
            putstr("run: argv too long\n");
            exit_protocol_status(1);
        }
        for (k, b) in s.bytes().enumerate() {
            // SAFETY：FWD_ARGV_VA + argv_len + k 在 W 块内（区 ≤ 1KiB）。
            unsafe {
                core::ptr::write_volatile((client::FWD_ARGV_VA + argv_len + k) as *mut u8, b)
            };
        }
        argv_len += s.len();
        unsafe { core::ptr::write_volatile((client::FWD_ARGV_VA + argv_len) as *mut u8, 0) };
        argv_len += 1;
    }

    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_RUN;
    msg.payload[4..8].copy_from_slice(&tag.to_le_bytes());
    msg.payload[8..12].copy_from_slice(&(argv_len as u32).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&(SHELL_ARGV_OFF as u32).to_le_bytes());
    msg.payload[16..24].copy_from_slice(&(w_hpa as u64).to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("run: pm send failed err ");
        putdec(serr as usize);
        putstr("\n");
        exit_protocol_status(1);
    }
    let reply = client::wait_reply(PM_PID, CMD_RUN);
    let err = client::vu32(&reply, 4);
    let pid = client::vu64(&reply, 8) as usize;
    if err != 0 || pid == 0 {
        putstr("run: pm CMD_RUN failed (err ");
        putdec(err as usize);
        putstr(")\n");
        exit_protocol_status(126);
    }
    if tag != APP_PATH && tag != APP_WASM {
        client::probe_exit(pid);
    }
    exit_protocol_status(client::vu32(&reply, 16))
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-run");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
