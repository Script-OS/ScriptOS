//! `/bin/ps` —— 活动进程清单与 `service-ipc-reg` 类型化指令契约查看工具。
//!
//! 用法：
//! - `ps`：列出当前 Workspace 内的活动进程表；
//! - `ps ipc`（或 `ps -i`）：经防 ABA 能力句柄向 `service-ipc-reg` 查询全部已注册服务的类型化指令签名表。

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
use shared::{Error, Message, HANDLE_RIGHT_SEND};
#[cfg(target_arch = "riscv64")]
use sos_services::cap_protocol::{CAP_FS_READ, CAP_FS_WRITE, CAP_STORE_READ};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::pm_protocol::{IP_PID, PM_PID};
#[cfg(target_arch = "riscv64")]
use sos_services::reg_protocol::CMD_QUERY_SCHEMA;
#[cfg(target_arch = "riscv64")]
use sos_services::schema::{decode_query_reply, encode_query_req, OpcodeSpec};
#[cfg(target_arch = "riscv64")]
use sos_services::shell_protocol::CMD_PS;
#[cfg(target_arch = "riscv64")]
use sos_services::syscall;

#[cfg(target_arch = "riscv64")]
fn trim_ascii(bytes: &[u8]) -> &[u8] {
    let mut end = bytes.len();
    while end > 0 && (bytes[end - 1] == b' ' || bytes[end - 1] == 0) {
        end -= 1;
    }
    &bytes[..end]
}

#[cfg(target_arch = "riscv64")]
fn print_spec(spec: &OpcodeSpec) {
    for &b in trim_ascii(&spec.mnem) {
        syscall::putchar(b);
    }
    putstr("(");
    putstr(spec.arg_label());
    putstr("->");
    putstr(spec.ret_label());
    putstr(")");
    let cm = spec.cap_mask as u32;
    if cm != 0 {
        putstr("[");
        if (cm & CAP_STORE_READ) != 0 {
            putstr("SR");
        }
        if (cm & CAP_FS_READ) != 0 {
            putstr("FR");
        }
        if (cm & CAP_FS_WRITE) != 0 {
            putstr("FW");
        }
        putstr("]");
    }
}

#[cfg(target_arch = "riscv64")]
fn show_ipc_schemas() {
    let (herr, reg_h) = syscall::handle_mint(IP_PID, HANDLE_RIGHT_SEND);
    if herr != Error::Success {
        putstr("ps ipc: handle_mint failed\n");
        exit_protocol_status(1);
    }

    let mut svc_idx = 0u8;
    let mut total_services = 0u8;
    loop {
        let msg = client::send_msg_mut();
        *msg = Message::new();
        encode_query_req(&mut msg.payload, svc_idx, 0);
        if syscall::handle_send(reg_h, msg) != Error::Success {
            putstr("ps ipc: query send failed\n");
            let _ = syscall::handle_drop(reg_h);
            exit_protocol_status(1);
        }
        let reply = client::wait_reply(IP_PID, CMD_QUERY_SCHEMA);
        let Some(first_page) = decode_query_reply(&reply.payload) else {
            break;
        };
        if svc_idx == 0 {
            total_services = first_page.total_services;
            putstr("ipc-reg schemas: ");
            putdec(total_services as usize);
            putstr(" services\n");
        }
        if svc_idx >= total_services || first_page.service_tag == 0 {
            break;
        }

        putstr("  ");
        let tag_bytes = first_page.service_tag.to_le_bytes();
        for &b in &tag_bytes {
            syscall::putchar(if b == 0 { b' ' } else { b });
        }
        putstr(" (pid ");
        putdec(first_page.owner_pid as usize);
        putstr(", v");
        putdec(first_page.version as usize);
        putstr("):");

        let mut printed = 0u8;
        for k in 0..first_page.returned_ops as usize {
            putstr(" ");
            print_spec(&first_page.ops[k]);
            printed += 1;
        }
        while printed < first_page.total_ops {
            let req = client::send_msg_mut();
            *req = Message::new();
            encode_query_req(&mut req.payload, svc_idx, printed);
            if syscall::handle_send(reg_h, req) != Error::Success {
                break;
            }
            let r2 = client::wait_reply(IP_PID, CMD_QUERY_SCHEMA);
            let Some(page) = decode_query_reply(&r2.payload) else {
                break;
            };
            if page.returned_ops == 0 {
                break;
            }
            for k in 0..page.returned_ops as usize {
                putstr(" ");
                print_spec(&page.ops[k]);
                printed += 1;
            }
        }
        putstr("\n");
        svc_idx += 1;
    }

    let _ = syscall::handle_drop(reg_h);
}

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    client::wait_go();
    if unsafe { argc() } >= 1 {
        if let Some(sub) = unsafe { arg(0) } {
            if sub == "ipc" || sub == "-i" {
                show_ipc_schemas();
                exit_protocol();
            }
        }
    }

    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_PS;
    let serr = client::send_to_service(0, PM_PID, msg);
    if serr != Error::Success {
        putstr("ps: pm send failed err ");
        putdec(serr as usize);
        putstr("\n");
        exit_protocol_status(1);
    }
    let reply = client::wait_reply(PM_PID, CMD_PS);
    let err = client::vu32(&reply, 4);
    let count = client::vu64(&reply, 8) as usize;
    if err != 0 {
        putstr("ps: pm error ");
        putdec(err as usize);
        putstr("\n");
        exit_protocol_status(1);
    }
    putstr("ps -> ");
    putdec(count);
    putstr(" entries (list printed by service-pm)\n");
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-ps");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
