//! `service-assembler` —— Cordis 风格包装配器、`/bin` 命令视图编排与包启动服务（固定 PID 7）。
//!
//! 职责：
//! - 启动准备阶段将缓存中的 `hello` 和故障演示包 `crash` 提交进 `service-store`，
//!   随后立即归还临时数据区块并通知 `service-pm`（`MAGIC_PREP_READY`）；
//! - 运行期响应 `CMD_LAUNCH`：从 `service-store` 检出目标包内容到共享区块；
//! - 验证共享候选清单并处理用户会话的列举、多版本图应用、导出与 `ADR-T3` `ActionView` 命令视图发布（`CMD_PKG_ACTION`）。

#![no_std]
#![no_main]

use core::cell::UnsafeCell;
use core::panic::PanicInfo;

use shared::{Error, Message};
use sos_services::action_view::{
    decode_action_mutation, decode_action_query_reply, encode_action_mutation,
    encode_action_query_by_index, ActionMutation, ActionName, ActionTarget, ACTION_NAME_MAX,
    ACTION_OP_BIND_PKG, ACTION_OP_LIST, MAX_ACTIONS,
};
use sos_services::asm_protocol::{
    CMD_ACTIVE_PACKAGES, CMD_APPLY_GRAPH, CMD_BOOT_GRAPH, CMD_PKG_ACTION, CMD_PKG_APPLY,
    CMD_PKG_EXPORT, CMD_PKG_LIST, MAX_ENTRIES, REALM_DEFAULT,
};
use sos_services::cap_protocol::{CAP_FS_READ, CAP_FS_WRITE, CAP_IPC_USE, CMD_CAP_QUERY_SCOPED};
use sos_services::console::{klog, putdec, putstr};
use sos_services::grant::{decode_scoped_query_reply, encode_scoped_query_req, QueryScope};
use sos_services::mm_protocol::{CMD_ALLOC, CMD_FREE, CMD_MAP, PERM_R, PERM_RW};
use sos_services::package_image::{boot_catalog, ActiveSelection, Carrier, Catalog};
use sos_services::pm_protocol::{
    CMD_INJECT_FAULT, CMD_MIRROR_ACTION, IP_PID, MAGIC_WITHDRAW, MAGIC_WITHDRAW_ACK, MM_PID, PM_PID,
};
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::reg_protocol::{CMD_ACTION_QUERY, CMD_ACTION_SET};
use sos_services::shell_protocol::{
    APP_VA_ASM, CMD_LAUNCH, CRASH_LEN, HELLO_CACHE_VA, HELLO_LEN, WHICH_CRASH, WHICH_HELLO,
};
use sos_services::store_protocol::{
    ASM_PID, CMD_CHECKOUT, CMD_LOAD_PACKAGES, CMD_PUT_DETACHED, CMD_SHUTDOWN, ERR_SUCCESS,
    MAGIC_GO_F1, MAGIC_PREP_READY, ST_PID,
};
use sos_services::syscall;
use sos_services::vfs_protocol::{DATA_OFF, FS_CONTENT_MAX};

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
#[export_name = "_start"]
pub extern "C" fn __service_entry() -> ! {
    rust_main()
}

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

    let mut inbox = Inbox {
        pending: [None; 8],
    };
    let scratch_hpa = mm_alloc(&mut inbox);
    boot_prep_packages(scratch_hpa, &mut inbox);
    mm_free(scratch_hpa, &mut inbox);
    let catalog = boot_catalog().filter(|c| c.verify());
    if let Some(c) = &catalog {
        if restore_packages(c, &mut inbox).is_err() {
            klog("[service-assembler] cannot restore package selection\n");
        }
    } else {
        klog("[service-assembler] invalid preinstalled package catalog\n");
    }
    klog("[service-assembler] ready (cordis package graph + action view)\n");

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
        if cmd == CMD_INJECT_FAULT && msg.sender as usize == PM_PID {
            unsafe {
                let _ = core::ptr::read_volatile(shared::USER_STACK_GUARD_VA as *const u8);
            }
        }
        if matches!(cmd, CMD_PKG_LIST | CMD_PKG_APPLY | CMD_PKG_EXPORT) {
            let need_write = cmd == CMD_PKG_APPLY;
            let result = authorize_user_session(msg.sender as usize, need_write, &mut inbox)
                .and_then(|()| catalog.as_ref().ok_or(Error::InvalidArg))
                .and_then(|c| manage_packages(c, &msg, &mut inbox));
            respond(msg.sender as usize, cmd, result);
        } else if cmd == CMD_PKG_ACTION {
            let need_write = msg.payload[1] != ACTION_OP_LIST;
            let result = authorize_user_session(msg.sender as usize, need_write, &mut inbox)
                .and_then(|()| catalog.as_ref().ok_or(Error::InvalidArg))
                .and_then(|c| manage_actions(c, &msg, &mut inbox));
            respond(msg.sender as usize, cmd, result);
        } else if cmd == CMD_LAUNCH {
            handle_launch(&msg, &mut inbox);
        } else if msg.sender as usize == PM_PID && cmd == CMD_SHUTDOWN {
            shutdown_flow(&mut inbox);
        }
    }
}

fn authorize_user_session(
    sender: usize,
    need_write: bool,
    inbox: &mut Inbox,
) -> Result<(), Error> {
    let rights = CAP_IPC_USE | if need_write { CAP_FS_WRITE } else { CAP_FS_READ };
    let mut req = Message::new();
    encode_scoped_query_req(
        &mut req.payload,
        sender as u16,
        rights,
        &QueryScope::ServiceTag(*b"asm "),
    );
    let err = syscall::ipc_send(PM_PID, &req);
    if err != Error::Success {
        return Err(err);
    }
    let rep = inbox.wait(PM_PID, CMD_CAP_QUERY_SCOPED);
    let info = decode_scoped_query_reply(&rep.payload)?;
    // 包上下文（pkg_id != 0）严禁篡改装配图或 `/bin` 命令视图。
    if info.principal.is_package_context() {
        return Err(Error::CapDenied);
    }
    Ok(())
}

fn registry_action_set(mutation: &ActionMutation, inbox: &mut Inbox) -> Result<u32, Error> {
    let mut req = Message::new();
    encode_action_mutation(&mut req.payload, CMD_ACTION_SET, mutation);
    let err = syscall::ipc_send(IP_PID, &req);
    if err != Error::Success {
        return Err(err);
    }
    let rep = inbox.wait(IP_PID, CMD_ACTION_SET);
    let code = u32::from_le_bytes(rep.payload[4..8].try_into().unwrap()) as usize;
    let status = shared::error_from_code(code);
    if status != Error::Success {
        return Err(status);
    }
    let count = u64::from_le_bytes(rep.payload[8..16].try_into().unwrap()) as u32;
    let mut mirror = Message::new();
    encode_action_mutation(&mut mirror.payload, CMD_MIRROR_ACTION, mutation);
    if syscall::ipc_send(PM_PID, &mirror) == Error::Success {
        let _ = inbox.wait(PM_PID, CMD_MIRROR_ACTION);
    }
    Ok(count)
}

fn manage_actions(catalog: &Catalog<'_>, msg: &Message, inbox: &mut Inbox) -> Result<u32, Error> {
    let op_code = msg.payload[1];
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    if op_code == ACTION_OP_LIST {
        let err = mm_map(hpa, APP_VA_ASM, PERM_RW, msg.sender, inbox);
        if err != Error::Success {
            return Err(err);
        }
        let dst = unsafe {
            core::slice::from_raw_parts_mut((APP_VA_ASM + DATA_OFF) as *mut u8, FS_CONTENT_MAX)
        };
        let res = format_action_list(catalog, dst, inbox);
        syscall::unmap_block(ASM_PID, APP_VA_ASM);
        return res;
    }
    if op_code == ACTION_OP_BIND_PKG {
        let nlen = msg.payload[2] as usize;
        if nlen == 0 || nlen > ACTION_NAME_MAX {
            return Err(Error::InvalidArg);
        }
        let name = ActionName::parse(&msg.payload[16..16 + nlen])?;
        let spec_len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
        if spec_len == 0 || spec_len > 128 {
            return Err(Error::InvalidArg);
        }
        let err = mm_map(hpa, APP_VA_ASM, PERM_R, msg.sender, inbox);
        if err != Error::Success {
            return Err(err);
        }
        let mut spec_buf = [0u8; 128];
        unsafe {
            core::ptr::copy_nonoverlapping(
                (APP_VA_ASM + DATA_OFF) as *const u8,
                spec_buf.as_mut_ptr(),
                spec_len,
            );
        }
        syscall::unmap_block(ASM_PID, APP_VA_ASM);
        let raw_spec = core::str::from_utf8(&spec_buf[..spec_len])
            .map_err(|_| Error::InvalidArg)?
            .trim();
        let rel = raw_spec.strip_prefix("/pkg/").unwrap_or(raw_spec);
        let ws_id = syscall::my_ws_id();
        let active = registry_request(CMD_ACTIVE_PACKAGES, ActiveSelection::EMPTY, inbox)?;
        let (slot, realm, _) = catalog
            .find_active_path(rel, active, ws_id)
            .ok_or(Error::NotFound)?;
        return registry_action_set(
            &ActionMutation::BindPkg {
                name,
                slot: slot as u8,
                realm: realm as u8,
            },
            inbox,
        );
    }
    let mutation = decode_action_mutation(&msg.payload, CMD_PKG_ACTION)?;
    registry_action_set(&mutation, inbox)
}

fn format_action_list(
    catalog: &Catalog<'_>,
    dest: &mut [u8],
    inbox: &mut Inbox,
) -> Result<u32, Error> {
    let mut pos = 0usize;
    for idx in 0..MAX_ACTIONS {
        let mut req = Message::new();
        encode_action_query_by_index(&mut req.payload, CMD_ACTION_QUERY, idx as u8);
        let err = syscall::ipc_send(IP_PID, &req);
        if err != Error::Success {
            return Err(err);
        }
        let rep = inbox.wait(IP_PID, CMD_ACTION_QUERY);
        let (total, entry_opt) = decode_action_query_reply(&rep.payload, CMD_ACTION_QUERY)?;
        if idx >= total as usize {
            break;
        }
        let Some(entry) = entry_opt else {
            break;
        };
        push_bytes(dest, &mut pos, b"/bin/")?;
        push_bytes(dest, &mut pos, entry.name.as_bytes())?;
        match entry.target {
            ActionTarget::TypedRpc { iface, op } => {
                push_bytes(dest, &mut pos, b" -> rpc ")?;
                push_bytes(dest, &mut pos, iface.as_trimmed())?;
                push_bytes(dest, &mut pos, b".")?;
                push_bytes(dest, &mut pos, op.as_trimmed())?;
                push_bytes(dest, &mut pos, b"\n")?;
            }
            ActionTarget::Package { slot, realm } => {
                push_bytes(dest, &mut pos, b" -> pkg /pkg/")?;
                if u32::from(realm) != REALM_DEFAULT {
                    push_bytes(dest, &mut pos, b"@")?;
                    push_u32(dest, &mut pos, u32::from(realm))?;
                    push_bytes(dest, &mut pos, b"/")?;
                }
                if let Some(pkg) = catalog.get(slot as usize) {
                    if !pkg.is_official() {
                        push_bytes(dest, &mut pos, pkg.source.as_bytes())?;
                        push_bytes(dest, &mut pos, b"/")?;
                    }
                    push_bytes(dest, &mut pos, pkg.name.as_bytes())?;
                    push_bytes(dest, &mut pos, b" (")?;
                    push_bytes(dest, &mut pos, pkg.version.as_bytes())?;
                    push_bytes(dest, &mut pos, b")\n")?;
                } else {
                    push_bytes(dest, &mut pos, b"?\n")?;
                }
            }
        }
    }
    Ok(pos as u32)
}

fn registry_request(
    cmd: u8,
    sel: ActiveSelection,
    inbox: &mut Inbox,
) -> Result<ActiveSelection, Error> {
    let mut req = Message::new();
    req.payload[0] = cmd;
    req.payload[8..16].copy_from_slice(&sel.to_u64().to_le_bytes());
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
    Ok(ActiveSelection::from_u64(u64::from_le_bytes(
        msg.payload[8..16].try_into().unwrap(),
    )))
}

fn restore_packages(catalog: &Catalog<'_>, inbox: &mut Inbox) -> Result<ActiveSelection, Error> {
    let mut req = Message::new();
    req.payload[0] = CMD_LOAD_PACKAGES;
    let err = syscall::ipc_send(ST_PID, &req);
    if err != Error::Success {
        return Err(err);
    }
    let reply = inbox.wait(ST_PID, CMD_LOAD_PACKAGES);
    let err =
        shared::error_from_code(u32::from_le_bytes(reply.payload[4..8].try_into().unwrap()) as usize);
    if err != Error::Success {
        return Err(err);
    }
    if reply.payload[16] == 0 {
        let ws_id = syscall::my_ws_id();
        registry_request(
            CMD_BOOT_GRAPH,
            catalog.initial_selection_for_ws(ws_id),
            inbox,
        )
    } else {
        let sel = ActiveSelection::from_u64(u64::from_le_bytes(
            reply.payload[8..16].try_into().unwrap(),
        ));
        registry_request(CMD_APPLY_GRAPH, sel, inbox)
    }
}

fn manage_packages(catalog: &Catalog<'_>, msg: &Message, inbox: &mut Inbox) -> Result<u32, Error> {
    let cmd = msg.payload[0];
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    if len > FS_CONTENT_MAX {
        return Err(Error::NoSpace);
    }
    let writable = matches!(cmd, CMD_PKG_LIST | CMD_PKG_EXPORT);
    let err = mm_map(
        hpa,
        APP_VA_ASM,
        if writable { PERM_RW } else { PERM_R },
        msg.sender,
        inbox,
    );
    if err != Error::Success {
        return Err(err);
    }
    let ws_id = syscall::my_ws_id();
    let data = (APP_VA_ASM + DATA_OFF) as *mut u8;
    let result = match cmd {
        CMD_PKG_LIST => registry_request(CMD_ACTIVE_PACKAGES, ActiveSelection::EMPTY, inbox)
            .and_then(|sel| {
                let dst = unsafe { core::slice::from_raw_parts_mut(data, FS_CONTENT_MAX) };
                list_packages(catalog, sel, ws_id, dst)
            }),
        CMD_PKG_EXPORT => registry_request(CMD_ACTIVE_PACKAGES, ActiveSelection::EMPTY, inbox)
            .and_then(|sel| {
                let dst = unsafe { core::slice::from_raw_parts_mut(data, FS_CONTENT_MAX) };
                catalog
                    .format_selection(sel, ws_id, dst)
                    .map(|n| n as u32)
            }),
        _ => {
            let graph = unsafe { core::slice::from_raw_parts(data, len) };
            catalog
                .parse_graph_for_ws(graph, ws_id)
                .and_then(|sel| registry_request(CMD_APPLY_GRAPH, sel, inbox))
                .map(|_| 0)
        }
    };
    syscall::unmap_block(ASM_PID, APP_VA_ASM);
    result
}

fn push_bytes(dest: &mut [u8], pos: &mut usize, bytes: &[u8]) -> Result<(), Error> {
    let end = pos.checked_add(bytes.len()).ok_or(Error::NoSpace)?;
    dest.get_mut(*pos..end)
        .ok_or(Error::NoSpace)?
        .copy_from_slice(bytes);
    *pos = end;
    Ok(())
}

fn push_u32(dest: &mut [u8], pos: &mut usize, mut v: u32) -> Result<(), Error> {
    let mut tmp = [0u8; 10];
    let mut i = tmp.len();
    loop {
        i -= 1;
        tmp[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    push_bytes(dest, pos, &tmp[i..])
}

fn list_packages(
    catalog: &Catalog<'_>,
    active: ActiveSelection,
    ws_id: u32,
    dest: &mut [u8],
) -> Result<u32, Error> {
    let mut length = 0usize;
    for slot in 0..catalog.len() {
        let p = catalog.get(slot).ok_or(Error::InvalidArg)?;
        if !p.visible_to(ws_id) {
            continue;
        }
        let carrier = match p.carrier {
            Carrier::Elf => "elf",
            Carrier::Wasm => "wasm",
        };
        if !p.is_official() {
            push_bytes(dest, &mut length, p.source.as_bytes())?;
            push_bytes(dest, &mut length, b"/")?;
        }
        push_bytes(dest, &mut length, p.name.as_bytes())?;
        push_bytes(dest, &mut length, b" ")?;
        push_bytes(dest, &mut length, p.version.as_bytes())?;
        push_bytes(dest, &mut length, b" ")?;
        push_bytes(dest, &mut length, carrier.as_bytes())?;

        let mut realms = [0u32; MAX_ENTRIES];
        let mut rcount = 0usize;
        for (s, r) in active.iter() {
            if s == slot && rcount < MAX_ENTRIES {
                realms[rcount] = r;
                rcount += 1;
            }
        }
        if rcount == 0 {
            push_bytes(dest, &mut length, b" available")?;
        } else if rcount == 1 && realms[0] == REALM_DEFAULT {
            push_bytes(dest, &mut length, b" active")?;
        } else {
            push_bytes(dest, &mut length, b" active ")?;
            for (idx, &r) in realms[..rcount].iter().enumerate() {
                if idx > 0 {
                    push_bytes(dest, &mut length, b",")?;
                }
                push_bytes(dest, &mut length, b"@")?;
                push_u32(dest, &mut length, r)?;
            }
        }
        if p.tenant_mask != u32::MAX {
            push_bytes(dest, &mut length, b" [private]")?;
        }
        push_bytes(dest, &mut length, b"\n")?;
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
    unsafe {
        core::ptr::copy_nonoverlapping(HELLO_CACHE_VA as *const u8, BLOCK_VA as *mut u8, HELLO_LEN);
    }
    let hello_rev = store_commit(hpa, HELLO_LEN, inbox).expect("hello package commit failed");
    unsafe { *HELLO_REV.0.get() = hello_rev };

    unsafe {
        core::ptr::write_bytes(BLOCK_VA as *mut u8, 0, CRASH_LEN);
    }
    let crash_rev = store_commit(hpa, CRASH_LEN, inbox).expect("crash package commit failed");
    unsafe { *CRASH_REV.0.get() = crash_rev };
}

fn handle_launch(msg: &Message, inbox: &mut Inbox) {
    let sender = msg.sender as usize;
    if sender != PM_PID {
        launch_reply(sender, Error::CapDenied, 0);
        return;
    }
    let which = msg.payload[1];
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let (rev, expect_len) = match which {
        WHICH_HELLO => (unsafe { *HELLO_REV.0.get() }, HELLO_LEN),
        WHICH_CRASH => (unsafe { *CRASH_REV.0.get() }, CRASH_LEN),
        _ => {
            launch_reply(sender, Error::InvalidArg, 0);
            return;
        }
    };

    let merr = mm_map(hpa, APP_VA_ASM, PERM_RW, sender as u32, inbox);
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

    launch_reply(sender, Error::Success, 0);
}

fn mm_map(hpa: usize, va: usize, perm: usize, expected_owner: u32, inbox: &mut Inbox) -> Error {
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_MAP;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    req.payload[12..20].copy_from_slice(&(va as u64).to_le_bytes());
    req.payload[20..28].copy_from_slice(&(perm as u64).to_le_bytes());
    req.payload[28..32].copy_from_slice(&expected_owner.to_le_bytes());
    let err = syscall::ipc_send(MM_PID, req);
    if err != Error::Success {
        return err;
    }
    let reply = inbox.wait(MM_PID, CMD_MAP);
    shared::error_from_code(u32::from_le_bytes(reply.payload[4..8].try_into().unwrap()) as usize)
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

// PM 和用户会话均使用同步请求。等待下游回复时按到达顺序保留交错请求。
struct Inbox {
    pending: [Option<Message>; 8],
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
        for i in 0..self.pending.len() {
            if let Some(m) = self.pending[i].take() {
                return m;
            }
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
            if matches!(
                op,
                CMD_PKG_LIST | CMD_PKG_APPLY | CMD_PKG_EXPORT | CMD_PKG_ACTION
            ) || (sender == PM_PID && matches!(op, CMD_LAUNCH | CMD_SHUTDOWN))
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
