//! `service-assembler` —— Cordis 风格包装配器与包启动服务（固定 PID 7）。
//!
//! 职责：
//! - 启动准备阶段将缓存中的 `hello` 和故障演示包 `crash` 提交进 `service-store`，
//!   随后立即归还临时数据区块并通知 `service-pm`（`MAGIC_PREP_READY`）；
//! - 运行期响应 `CMD_LAUNCH`：从 `service-store` 检出目标包内容到共享区块并调用微内核 `process_create`；
//! - 验证共享候选清单并处理 Shell 的列举与提交请求。图、提供键与订阅由 REG 在一次消息中发布。

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::cell::UnsafeCell;
use core::panic::PanicInfo;

global_asm!(include_str!("../../entry.S"));

use shared::{Error, Message};
use sos_services::asm_protocol::{CMD_ACTIVE_PACKAGES, CMD_APPLY_GRAPH, CMD_BOOT_GRAPH, CMD_PKG_APPLY, CMD_PKG_LIST};
use sos_services::console::{putdec, putstr};
use sos_services::mm_protocol::{CMD_ALLOC, CMD_FREE, PERM_R, PERM_RW};
use sos_services::package_image::{boot_catalog, Carrier, Catalog};
use sos_services::pm_protocol::{IP_PID, MAGIC_WITHDRAW, MAGIC_WITHDRAW_ACK, MM_PID, PM_PID};
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::shell_protocol::{
    APP_VA_ASM, CMD_LAUNCH, CRASH_LEN, HELLO_CACHE_VA, HELLO_LEN, SHELL_PID, WHICH_CRASH, WHICH_HELLO,
};
use sos_services::store_protocol::{
    ASM_PID, CMD_CHECKOUT, CMD_LOAD_PACKAGES, CMD_PUT_DETACHED, CMD_SHUTDOWN, ERR_SUCCESS, MAGIC_GO_F1, MAGIC_PREP_READY,
    ST_PID,
};
use sos_services::syscall;
use sos_services::vfs_protocol::{DATA_OFF, FS_CONTENT_MAX};

const BLOCK_VA: usize = 0x5000_0000;

struct RevCell(UnsafeCell<[u8; 32]>);
unsafe impl Sync for RevCell {}
static HELLO_REV: RevCell = RevCell(UnsafeCell::new([0; 32]));
static CRASH_REV: RevCell = RevCell(UnsafeCell::new([0; 32]));

struct RecvBuf(UnsafeCell<Message>);
unsafe impl Sync for RecvBuf {}
static RECV: RecvBuf = RecvBuf(UnsafeCell::new(Message::new()));

struct SendBuf(UnsafeCell<Message>);
unsafe impl Sync for SendBuf {}
static SEND: SendBuf = SendBuf(UnsafeCell::new(Message::new()));

#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        if syscall::ipc_recv(msg) == Error::Success
            && msg.payload[0..4] == MAGIC_GO_F1.to_le_bytes()
        {
            break;
        }
    }

    let mut inbox = Inbox { pending: [None; 2] };
    let scratch_hpa = mm_alloc(&mut inbox);
    boot_prep_packages(scratch_hpa, &mut inbox);
    mm_free(scratch_hpa, &mut inbox);
    let catalog = boot_catalog().filter(|c| c.verify());
    if let Some(c) = &catalog {
        if restore_packages(c, &mut inbox).is_err() {
            putstr("[service-assembler] cannot restore package selection\n");
        }
    } else {
        putstr("[service-assembler] invalid preinstalled package catalog\n");
    }

    let ack = unsafe { &mut *SEND.0.get() };
    *ack = Message::new();
    ack.payload[0..4].copy_from_slice(&MAGIC_PREP_READY.to_le_bytes());
    if syscall::ipc_send(PM_PID, ack) != Error::Success {
        putstr("[service-assembler] PANIC: prep-ready send failed\n");
        loop {}
    }

    loop {
        let msg = inbox.next();
        if acknowledge_withdraw(&msg) {
            continue;
        }
        let cmd = msg.payload[0];
        if matches!(cmd, CMD_PKG_LIST | CMD_PKG_APPLY) {
            let result = if msg.sender as usize != SHELL_PID {
                Err(Error::CapDenied)
            } else {
                catalog
                    .as_ref()
                    .ok_or(Error::InvalidArg)
                    .and_then(|c| manage_packages(c, &msg, &mut inbox))
            };
            respond(msg.sender as usize, cmd, result);
        } else if msg.sender as usize == PM_PID && cmd == CMD_LAUNCH {
            handle_launch(&msg, &mut inbox);
        } else if msg.sender as usize == PM_PID && cmd == CMD_SHUTDOWN {
            shutdown_flow(&mut inbox);
        }
    }
}

fn registry_request(cmd: u8, mask: u32, inbox: &mut Inbox) -> Result<u32, Error> {
    let mut req = Message::new();
    req.payload[0] = cmd;
    req.payload[8..12].copy_from_slice(&mask.to_le_bytes());
    let error = syscall::ipc_send(IP_PID, &req);
    if error != Error::Success {
        return Err(error);
    }
    let msg = inbox.wait(IP_PID, cmd);
    let error =
        shared::error_from_code(u32::from_le_bytes(msg.payload[4..8].try_into().unwrap()) as usize);
    if error != Error::Success {
        return Err(error);
    }
    Ok(u32::from_le_bytes(msg.payload[8..12].try_into().unwrap()))
}

fn restore_packages(catalog: &Catalog<'_>, inbox: &mut Inbox) -> Result<u32, Error> {
    let mut req = Message::new();
    req.payload[0] = CMD_LOAD_PACKAGES;
    let err = syscall::ipc_send(ST_PID, &req);
    if err != Error::Success {
        return Err(err);
    }
    let reply = inbox.wait(ST_PID, CMD_LOAD_PACKAGES);
    let err = shared::error_from_code(u32::from_le_bytes(reply.payload[4..8].try_into().unwrap()) as usize);
    if err != Error::Success {
        return Err(err);
    }
    if reply.payload[16] == 0 {
        registry_request(CMD_BOOT_GRAPH, catalog.initial_mask(), inbox)
    } else {
        let mask = u32::from_le_bytes(reply.payload[8..12].try_into().unwrap());
        registry_request(CMD_APPLY_GRAPH, mask, inbox)
    }
}

fn manage_packages(catalog: &Catalog<'_>, msg: &Message, inbox: &mut Inbox) -> Result<u32, Error> {
    let cmd = msg.payload[0];
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    if len > FS_CONTENT_MAX {
        return Err(Error::NoSpace);
    }
    let writable = cmd == CMD_PKG_LIST;
    let err = syscall::map_block(
        ASM_PID,
        APP_VA_ASM,
        hpa,
        if writable { PERM_RW } else { PERM_R },
    );
    if err != Error::Success {
        return Err(err);
    }
    let data = (APP_VA_ASM + DATA_OFF) as *mut u8;
    let result = if writable {
        registry_request(CMD_ACTIVE_PACKAGES, 0, inbox).and_then(|mask| {
            // Shell 单线程等待回复，工作块在回复前由此次请求独占。
            let dst = unsafe { core::slice::from_raw_parts_mut(data, FS_CONTENT_MAX) };
            list_packages(catalog, mask, dst)
        })
    } else {
        let graph = unsafe { core::slice::from_raw_parts(data, len) };
        catalog
            .graph_mask(graph)
            .and_then(|mask| registry_request(CMD_APPLY_GRAPH, mask, inbox))
            .map(|_| 0)
    };
    syscall::unmap_block(ASM_PID, APP_VA_ASM);
    result
}

fn list_packages(catalog: &Catalog<'_>, active: u32, dest: &mut [u8]) -> Result<u32, Error> {
    let mut length = 0;
    for slot in 0..catalog.len() {
        let p = catalog.get(slot).ok_or(Error::InvalidArg)?;
        let carrier = match p.carrier {
            Carrier::Elf => "elf",
            Carrier::Wasm => "wasm",
        };
        let state = if active & (1 << slot) != 0 {
            " active\n"
        } else {
            " available\n"
        };
        for field in [p.name, " ", p.version, " ", carrier, state] {
            let end = length + field.len();
            dest.get_mut(length..end)
                .ok_or(Error::NoSpace)?
                .copy_from_slice(field.as_bytes());
            length = end;
        }
    }
    Ok(length as u32)
}

fn respond(to: usize, cmd: u8, result: Result<u32, Error>) {
    let mut response = Message::new();
    response.payload[0] = cmd;
    let (err, value) = match result {
        Ok(value) => (Error::Success, value),
        Err(e) => (e, 0),
    };
    response.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    response.payload[8..12].copy_from_slice(&value.to_le_bytes());
    let _ = syscall::ipc_send(to, &response);
}

fn acknowledge_withdraw(msg: &Message) -> bool {
    if msg.sender as usize != PM_PID || msg.payload[..4] != MAGIC_WITHDRAW.to_le_bytes() {
        return false;
    }
    // REG 在回复 PM 的 DEREG_PROC 之前已撤出依赖闭包。
    let mut ack = Message::new();
    ack.payload[..4].copy_from_slice(&MAGIC_WITHDRAW_ACK.to_le_bytes());
    ack.payload[4..8].copy_from_slice(&msg.payload[4..8]);
    let _ = syscall::ipc_send(PM_PID, &ack);
    true
}

fn shutdown_flow(inbox: &mut Inbox) -> ! {
    let mut req = Message::new();
    req.payload[0] = CMD_EXIT_REQUEST;
    let _ = syscall::ipc_send(PM_PID, &req);
    inbox.wait(PM_PID, CMD_EXIT_REQUEST);
    syscall::process_exit()
}

fn boot_prep_packages(hpa: usize, inbox: &mut Inbox) {
    // 1. Commit `hello` package from shared read-only package cache.
    unsafe {
        core::ptr::copy_nonoverlapping(HELLO_CACHE_VA as *const u8, BLOCK_VA as *mut u8, HELLO_LEN);
    }
    let hello_rev = store_commit(hpa, HELLO_LEN, inbox).expect("hello package commit failed");
    unsafe { *HELLO_REV.0.get() = hello_rev };

    // 2. Commit `crash` 64-byte fault test blob (all zeros = RV64 `unimp`).
    unsafe {
        core::ptr::write_bytes(BLOCK_VA as *mut u8, 0, CRASH_LEN);
    }
    let crash_rev = store_commit(hpa, CRASH_LEN, inbox).expect("crash package commit failed");
    unsafe { *CRASH_REV.0.get() = crash_rev };
}

fn handle_launch(msg: &Message, inbox: &mut Inbox) {
    let sender = msg.sender as usize;
    let which = msg.payload[1];
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let size = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let (rev, expect_len) = match which {
        WHICH_HELLO => (unsafe { *HELLO_REV.0.get() }, HELLO_LEN),
        WHICH_CRASH => (unsafe { *CRASH_REV.0.get() }, CRASH_LEN),
        _ => {
            launch_reply(sender, Error::InvalidArg, 0);
            return;
        }
    };

    let merr = syscall::map_block(ASM_PID, APP_VA_ASM, hpa, PERM_RW);
    if merr != Error::Success {
        launch_reply(sender, merr, 0);
        return;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(rev.as_ptr(), APP_VA_ASM as *mut u8, 32);
    }

    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_CHECKOUT;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    if syscall::ipc_send(ST_PID, req) != Error::Success {
        syscall::unmap_block(ASM_PID, APP_VA_ASM);
        launch_reply(sender, Error::InvalidPid, 0);
        return;
    }
    let reply = inbox.wait(ST_PID, CMD_CHECKOUT);
    let reply_err = u32::from_le_bytes(reply.payload[4..8].try_into().unwrap());
    let len = u64::from_le_bytes(reply.payload[8..16].try_into().unwrap()) as usize;
    syscall::unmap_block(ASM_PID, APP_VA_ASM);
    if reply_err != ERR_SUCCESS || len != expect_len {
        launch_reply(sender, Error::InvalidArg, 0);
        return;
    }

    let (cerr, pid) = syscall::process_create(hpa, size, 0x4000_0000);
    launch_reply(sender, cerr, pid);
}

fn launch_reply(to: usize, err: Error, pid: usize) {
    let reply = unsafe { &mut *SEND.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_LAUNCH;
    reply.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&(pid as u64).to_le_bytes());
    let _ = syscall::ipc_send(to, reply);
}

fn mm_alloc(inbox: &mut Inbox) -> usize {
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_ALLOC;
    if syscall::ipc_send(MM_PID, req) != Error::Success {
        putstr("[service-assembler] alloc send failed\n");
        loop {}
    }
    let reply = inbox.wait(MM_PID, CMD_ALLOC);
    let reply_err = u32::from_le_bytes(reply.payload[4..8].try_into().unwrap());
    if reply_err != 0 {
        putstr("[service-assembler] alloc failed\n");
        loop {}
    }
    u64::from_le_bytes(reply.payload[16..24].try_into().unwrap()) as usize
}

fn mm_free(hpa: usize, inbox: &mut Inbox) {
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_FREE;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    if syscall::ipc_send(MM_PID, req) != Error::Success {
        putstr("[service-assembler] free send failed\n");
        loop {}
    }
    let reply = inbox.wait(MM_PID, CMD_FREE);
    if reply.payload[4..8] != 0u32.to_le_bytes() {
        putstr("[service-assembler] free failed\n");
        loop {}
    }
}

fn store_commit(hpa: usize, len: usize, inbox: &mut Inbox) -> Option<[u8; 32]> {
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_PUT_DETACHED;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    req.payload[12..16].copy_from_slice(&(len as u32).to_le_bytes());
    if syscall::ipc_send(ST_PID, req) != Error::Success {
        return None;
    }
    let reply = inbox.wait(ST_PID, CMD_PUT_DETACHED);
    let reply_err = u32::from_le_bytes(reply.payload[4..8].try_into().unwrap());
    if reply_err != ERR_SUCCESS {
        return None;
    }
    let mut rev = [0u8; 32];
    unsafe {
        core::ptr::copy_nonoverlapping(BLOCK_VA as *const u8, rev.as_mut_ptr(), 32);
    }
    Some(rev)
}

// PM 和 Shell 使用同步请求。等待下游回复时保留交错到达的管理消息，按原顺序分派。
struct Inbox {
    pending: [Option<Message>; 2],
}

impl Inbox {
    fn receive() -> Message {
        let mut msg = Message::new();
        if syscall::ipc_recv(&mut msg) != Error::Success {
            panic!("assembler receive failed");
        }
        msg
    }
    fn next(&mut self) -> Message {
        if let Some(m) = self.pending[0].take() {
            self.pending[0] = self.pending[1].take();
            return m;
        }
        Self::receive()
    }
    fn wait(&mut self, peer: usize, cmd: u8) -> Message {
        loop {
            let msg = Self::receive();
            if msg.sender as usize == peer && msg.payload[0] == cmd {
                return msg;
            }
            if acknowledge_withdraw(&msg) {
                continue;
            }
            let sender = msg.sender as usize;
            let op = msg.payload[0];
            if matches!(op, CMD_PKG_LIST | CMD_PKG_APPLY) && sender != SHELL_PID {
                respond(sender, op, Err(Error::CapDenied));
            } else if (sender == SHELL_PID && matches!(op, CMD_PKG_LIST | CMD_PKG_APPLY))
                || (sender == PM_PID && matches!(op, CMD_LAUNCH | CMD_SHUTDOWN))
            {
                if let Some(slot) = self.pending.iter_mut().find(|s| s.is_none()) {
                    *slot = Some(msg);
                } else {
                    respond(sender, op, Err(Error::QueueFull));
                }
            }
        }
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[service-assembler] PANIC: ");
    if let Some(loc) = info.location() {
        putstr(loc.file());
        putstr(":");
        putdec(loc.line() as usize);
    }
    putstr("\n");
    loop {}
}
