//! `service-assembler` —— Cordis 风格包装配器、在线可写 `Lore CAS` 动态包安装器与 `/bin` 命令视图编排服务（固定 PID 7）。
//!
//! 职责：
//! - 启动准备阶段将缓存中的 `hello` 和故障演示包 `crash` 提交进 `service-store`，
//!   随后立即归还临时数据区块并通知 `service-pm`（`MAGIC_PREP_READY`）；
//! - 运行期响应 `CMD_LAUNCH`：从 `service-store` 检出目标包内容到共享区块；
//! - 统一管理静态预封存目录（槽位 `0..15`）与运行期在线可写 `Lore CAS` 动态包目录（槽位 `16..31`，
//!   `CMD_PKG_INSTALL` / `CMD_PKG_UNINSTALL`），支持完整 Cordis `provides`/`deps`、多 Realm 激活、
//!   `ActionView`（`CMD_PKG_ACTION`）与跨冷重启持久化。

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
    QuarantineReport, CMD_ACTIVE_PACKAGES, CMD_APPLY_GRAPH, CMD_BOOT_GRAPH, CMD_PKG_ACTION,
    CMD_PKG_APPLY, CMD_PKG_EXPORT, CMD_PKG_INSTALL, CMD_PKG_LIST, CMD_PKG_UNINSTALL,
    CMD_PKG_VERIFY, MAX_ENTRIES, QBOX_REPORT_WIRE_LEN, REALM_DEFAULT,
};
use sos_services::bin_protocol::IMAGE_CAP;
use sos_services::cap_protocol::{CAP_FS_READ, CAP_FS_WRITE, CAP_IPC_USE, CMD_CAP_QUERY_SCOPED};
use sos_services::console::{klog, putdec, putstr};
use sos_services::grant::{decode_scoped_query_reply, encode_scoped_query_req, QueryScope};
use sos_services::mm_protocol::{CMD_ALLOC, CMD_FREE, CMD_MAP, PERM_R, PERM_RW};
use sos_services::package_image::{
    boot_catalog, parse_package_spec, ActiveSelection, Carrier, DynPkgInstallHeader, DynPkgTable,
    UnifiedCatalog, DYN_PKG_FLAG_VERIFIED, DYN_PKG_INSTALL_HDR_LEN, DYN_PKG_SLOT_BASE,
};
use sos_services::pm_protocol::{
    CMD_INJECT_FAULT, CMD_MIRROR_ACTION, CMD_QUARANTINE_TRIAL, IP_PID, MAGIC_WITHDRAW,
    MAGIC_WITHDRAW_ACK, MM_PID, PM_PID,
};
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::reg_protocol::{CMD_ACTION_QUERY, CMD_ACTION_SET};
use sos_services::shell_protocol::{
    APP_VA_ASM, CMD_LAUNCH, CRASH_LEN, HELLO_CACHE_VA, HELLO_LEN, WHICH_CRASH, WHICH_HELLO,
};
use sos_services::store_protocol::{
    ASM_PID, CMD_CHECKOUT, CMD_DYN_PKG_INSTALL, CMD_DYN_PKG_REMOVE, CMD_DYN_PKG_SET_FLAGS,
    CMD_LOAD_PACKAGES, CMD_PUT_DETACHED, CMD_SHUTDOWN, ERR_NO_SPACE as STORE_ERR_NO_SPACE,
    ERR_OBJECT_NOT_FOUND as STORE_ERR_OBJECT_NOT_FOUND, ERR_SUCCESS, MAGIC_GO_F1,
    MAGIC_PREP_READY, ST_PID,
};
use sos_services::syscall;
use sos_services::vfs_protocol::{
    CMD_READ as VFS_CMD_READ, DATA_OFF, ERR_CAP_DENIED as VFS_ERR_CAP_DENIED,
    ERR_NOENT as VFS_ERR_NOENT, ERR_SUCCESS as VFS_ERR_SUCCESS, FS_CONTENT_MAX, READ_FOR_PID_OFF,
    VFS_PID,
};

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
#[export_name = "_start"]
pub extern "C" fn __service_entry() -> ! {
    rust_main()
}

const BLOCK_VA: usize = 0x5000_0000;
const INSTALL_STAGE_HDR_OFF: usize = 128;
const INSTALL_STAGE_DATA_OFF: usize = INSTALL_STAGE_HDR_OFF + DYN_PKG_INSTALL_HDR_LEN;
const QBOX_ARGS_OFF: usize = IMAGE_CAP;
const QBOX_ARGS_MAX: usize = 256;
const QBOX_REPORT_OFF: usize = IMAGE_CAP + QBOX_ARGS_MAX;
const QBOX_HDR_OFF: usize = QBOX_REPORT_OFF + QBOX_REPORT_WIRE_LEN;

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

fn query_unified_catalog(inbox: &mut Inbox) -> Result<UnifiedCatalog<'static>, Error> {
    let boot = boot_catalog().filter(|c| c.verify());
    if boot.is_none() {
        return Err(Error::InvalidArg);
    }
    let dyn_table = DynPkgTable::query_with(|req| {
        let send = unsafe { &mut *SEND.0.get() };
        *send = *req;
        if syscall::ipc_send(ST_PID, send) != Error::Success {
            return None;
        }
        Some(inbox.wait(ST_PID, req.payload[0]))
    });
    Ok(UnifiedCatalog::new(boot, dyn_table))
}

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
    match query_unified_catalog(&mut inbox) {
        Ok(c) => {
            if restore_packages(&c, &mut inbox).is_err() {
                klog("[service-assembler] cannot restore package selection\n");
            }
        }
        Err(_) => klog("[service-assembler] invalid preinstalled package catalog\n"),
    }
    klog("[service-assembler] ready (unified static+Lore-CAS dynamic package graph)\n");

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
                .and_then(|()| query_unified_catalog(&mut inbox))
                .and_then(|c| manage_packages(&c, &msg, &mut inbox));
            respond(msg.sender as usize, cmd, result);
        } else if cmd == CMD_PKG_ACTION {
            let need_write = msg.payload[1] != ACTION_OP_LIST;
            let result = authorize_user_session(msg.sender as usize, need_write, &mut inbox)
                .and_then(|()| query_unified_catalog(&mut inbox))
                .and_then(|c| manage_actions(&c, &msg, &mut inbox));
            respond(msg.sender as usize, cmd, result);
        } else if cmd == CMD_PKG_INSTALL {
            let result = authorize_user_session(msg.sender as usize, true, &mut inbox)
                .and_then(|()| handle_pkg_install(&msg, &mut inbox));
            respond(msg.sender as usize, cmd, result);
        } else if cmd == CMD_PKG_UNINSTALL {
            let result = authorize_user_session(msg.sender as usize, true, &mut inbox)
                .and_then(|()| handle_pkg_uninstall(&msg, &mut inbox));
            respond(msg.sender as usize, cmd, result);
        } else if cmd == CMD_PKG_VERIFY {
            let result = authorize_user_session(msg.sender as usize, true, &mut inbox)
                .and_then(|()| handle_pkg_verify(&msg, &mut inbox));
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
    // 包上下文（pkg_id != 0）严禁篡改装配图、在线包表或 `/bin` 命令视图。
    if info.principal.is_package_context() {
        return Err(Error::CapDenied);
    }
    Ok(())
}

fn handle_pkg_install(msg: &Message, inbox: &mut Inbox) -> Result<u32, Error> {
    let caller = msg.sender as usize;
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let req_len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let max_req = DYN_PKG_INSTALL_HDR_LEN + shared::app_fs::PATH_MAX;
    if req_len <= DYN_PKG_INSTALL_HDR_LEN || req_len > max_req {
        return Err(Error::InvalidArg);
    }
    let merr = mm_map(hpa, APP_VA_ASM, PERM_R, msg.sender, inbox);
    if merr != Error::Success {
        return Err(merr);
    }
    let mut req_buf = [0u8; DYN_PKG_INSTALL_HDR_LEN + shared::app_fs::PATH_MAX];
    unsafe {
        core::ptr::copy_nonoverlapping(
            (APP_VA_ASM + DATA_OFF) as *const u8,
            req_buf.as_mut_ptr(),
            req_len,
        );
    }
    syscall::unmap_block(ASM_PID, APP_VA_ASM);

    let mut hdr =
        DynPkgInstallHeader::decode(&req_buf[..DYN_PKG_INSTALL_HDR_LEN]).ok_or(Error::InvalidArg)?;
    let path_len = req_len - DYN_PKG_INSTALL_HDR_LEN;
    if usize::from(hdr.path_len) != path_len {
        return Err(Error::InvalidArg);
    }
    let vfs_path = &req_buf[DYN_PKG_INSTALL_HDR_LEN..req_len];
    if vfs_path.is_empty()
        || vfs_path[0] != b'/'
        || vfs_path.contains(&0)
        || core::str::from_utf8(vfs_path).is_err()
    {
        return Err(Error::InvalidArg);
    }
    let (Some(src_s), Some(name_s), Some(ver_s)) =
        (hdr.source_str(), hdr.name_str(), hdr.version_str())
    else {
        return Err(Error::InvalidArg);
    };
    let catalog = query_unified_catalog(inbox)?;
    if catalog.find_version(src_s, name_s, ver_s).is_some() {
        return Err(Error::InvalidArg);
    }

    let stage_hpa = try_mm_alloc(BLOCK_VA, inbox)?;
    let read_res = vfs_stage_binary(caller, stage_hpa, vfs_path, inbox);
    let payload_len = match read_res {
        Ok(n) if n > 0 => n,
        Ok(_) => {
            mm_free(stage_hpa, inbox);
            return Err(Error::InvalidArg);
        }
        Err(e) => {
            mm_free(stage_hpa, inbox);
            return Err(e);
        }
    };

    hdr.payload_len = payload_len as u32;
    if hdr.tenant_mask == 0 {
        hdr.tenant_mask = u32::MAX;
    }
    let mut hdr_wire = [0u8; DYN_PKG_INSTALL_HDR_LEN];
    hdr.encode(&mut hdr_wire);
    unsafe {
        core::ptr::copy_nonoverlapping(
            hdr_wire.as_ptr(),
            (BLOCK_VA + INSTALL_STAGE_HDR_OFF) as *mut u8,
            DYN_PKG_INSTALL_HDR_LEN,
        );
    }

    let total_store_len = DYN_PKG_INSTALL_HDR_LEN + payload_len;
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_DYN_PKG_INSTALL;
    req.payload[4..12].copy_from_slice(&(stage_hpa as u64).to_le_bytes());
    req.payload[12..16].copy_from_slice(&(total_store_len as u32).to_le_bytes());
    req.payload[20..24].copy_from_slice(&(INSTALL_STAGE_HDR_OFF as u32).to_le_bytes());
    if syscall::ipc_send(ST_PID, req) != Error::Success {
        mm_free(stage_hpa, inbox);
        return Err(Error::Io);
    }
    let rep = inbox.wait(ST_PID, CMD_DYN_PKG_INSTALL);
    mm_free(stage_hpa, inbox);

    let code = u32::from_le_bytes(rep.payload[4..8].try_into().unwrap());
    if code != ERR_SUCCESS {
        return Err(match code {
            STORE_ERR_NO_SPACE => Error::NoSpace,
            _ => Error::InvalidArg,
        });
    }
    let slot = u64::from_le_bytes(rep.payload[8..16].try_into().unwrap()) as u32;
    Ok(slot)
}

/// Stream candidate package binary from `service-vfs` into `[BLOCK_VA + INSTALL_STAGE_DATA_OFF ..)`
/// using `READ_FOR_PID_OFF = caller` so `VFS` enforces the caller's exact `CAP_FS_READ` & `/safe` lease!
fn vfs_stage_binary(
    caller: usize,
    stage_hpa: usize,
    vfs_path: &[u8],
    inbox: &mut Inbox,
) -> Result<usize, Error> {
    if caller > u8::MAX as usize {
        return Err(Error::InvalidPid);
    }
    unsafe {
        core::ptr::copy_nonoverlapping(vfs_path.as_ptr(), BLOCK_VA as *mut u8, vfs_path.len());
    }
    let mut total = 0usize;
    loop {
        let rem_cap = (IMAGE_CAP + 1).saturating_sub(total);
        if rem_cap == 0 {
            return Err(Error::NoSpace);
        }
        let chunk = rem_cap.min(FS_CONTENT_MAX);
        let dst_off = INSTALL_STAGE_DATA_OFF + total;
        let req = unsafe { &mut *SEND.0.get() };
        *req = Message::new();
        req.payload[0] = VFS_CMD_READ;
        req.payload[READ_FOR_PID_OFF] = caller as u8;
        req.payload[4..12].copy_from_slice(&(stage_hpa as u64).to_le_bytes());
        req.payload[12..16].copy_from_slice(&0u32.to_le_bytes());
        req.payload[16..20].copy_from_slice(&(vfs_path.len() as u32).to_le_bytes());
        req.payload[20..24].copy_from_slice(&(dst_off as u32).to_le_bytes());
        req.payload[24..28].copy_from_slice(&(chunk as u32).to_le_bytes());
        req.payload[28..32].copy_from_slice(&(total as u32).to_le_bytes());
        if syscall::ipc_send(VFS_PID, req) != Error::Success {
            return Err(Error::Io);
        }
        let rep = inbox.wait(VFS_PID, VFS_CMD_READ);
        let code = u32::from_le_bytes(rep.payload[4..8].try_into().unwrap());
        if code != VFS_ERR_SUCCESS {
            return Err(match code {
                VFS_ERR_NOENT => Error::NotFound,
                VFS_ERR_CAP_DENIED => Error::CapDenied,
                _ => Error::InvalidArg,
            });
        }
        let got = u64::from_le_bytes(rep.payload[8..16].try_into().unwrap()) as usize;
        if got > chunk {
            return Err(Error::Io);
        }
        total += got;
        if total > IMAGE_CAP {
            return Err(Error::NoSpace);
        }
        if got < chunk {
            break;
        }
    }
    Ok(total)
}

fn handle_pkg_uninstall(msg: &Message, inbox: &mut Inbox) -> Result<u32, Error> {
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let spec_len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    if spec_len == 0 || spec_len > 96 {
        return Err(Error::InvalidArg);
    }
    let merr = mm_map(hpa, APP_VA_ASM, PERM_R, msg.sender, inbox);
    if merr != Error::Success {
        return Err(merr);
    }
    let mut spec_buf = [0u8; 96];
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
    let (id_part, ver_opt) = match raw_spec.split_once('@') {
        Some((id, ver)) if !ver.is_empty() => (id, Some(ver)),
        Some(_) => return Err(Error::InvalidArg),
        None => (raw_spec, None),
    };
    let (source, name) = parse_package_spec(id_part).ok_or(Error::InvalidArg)?;
    let ws_id = syscall::my_ws_id();
    let catalog = query_unified_catalog(inbox)?;

    let target_slot = if let Some(ver) = ver_opt {
        let (slot, entry) = catalog
            .find_version_for_ws(source, name, ver, ws_id)
            .ok_or(Error::NotFound)?;
        if !entry.is_dynamic() {
            return Err(Error::CapDenied);
        }
        slot
    } else {
        let mut found_dyn: Option<usize> = None;
        let mut has_static = false;
        for (slot, p) in catalog.iter_slots() {
            if p.source == source && p.name == name && p.visible_to(ws_id) {
                if p.is_dynamic() {
                    if found_dyn.is_some() {
                        return Err(Error::InvalidArg);
                    }
                    found_dyn = Some(slot);
                } else {
                    has_static = true;
                }
            }
        }
        match found_dyn {
            Some(s) => s,
            None if has_static => return Err(Error::CapDenied),
            None => return Err(Error::NotFound),
        }
    };

    let active = registry_request(CMD_ACTIVE_PACKAGES, ActiveSelection::EMPTY, inbox)?;
    if active.iter().any(|(s, _)| s == target_slot) {
        return Err(Error::CapDenied);
    }
    // Guarantee `stable_name_id` of any currently active higher slot sharing `(source, name)` never shifts!
    let has_lower_same_identity = catalog
        .iter_slots()
        .any(|(s, p)| s < target_slot && p.source == source && p.name == name);
    if !has_lower_same_identity {
        for (s_act, _) in active.iter() {
            if s_act > target_slot {
                if let Some(p_act) = catalog.get(s_act) {
                    if p_act.source == source && p_act.name == name {
                        return Err(Error::CapDenied);
                    }
                }
            }
        }
    }

    let slot_off = (target_slot - DYN_PKG_SLOT_BASE) as u8;
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_DYN_PKG_REMOVE;
    req.payload[1] = slot_off;
    if syscall::ipc_send(ST_PID, req) != Error::Success {
        return Err(Error::Io);
    }
    let rep = inbox.wait(ST_PID, CMD_DYN_PKG_REMOVE);
    let code = u32::from_le_bytes(rep.payload[4..8].try_into().unwrap());
    if code != ERR_SUCCESS {
        return Err(match code {
            STORE_ERR_OBJECT_NOT_FOUND => Error::NotFound,
            _ => Error::Io,
        });
    }
    Ok(target_slot as u32)
}

fn handle_pkg_verify(msg: &Message, inbox: &mut Inbox) -> Result<u32, Error> {
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let spec_len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let args_len = u32::from_le_bytes(msg.payload[16..20].try_into().unwrap()) as usize;
    let timeout_ms = u32::from_le_bytes(msg.payload[20..24].try_into().unwrap());
    let arg_count = msg.payload[24];
    if spec_len == 0 || spec_len > 96 || args_len > QBOX_ARGS_MAX || arg_count > 8 {
        return Err(Error::InvalidArg);
    }
    if (arg_count == 0) != (args_len == 0) {
        return Err(Error::InvalidArg);
    }

    let merr = mm_map(hpa, APP_VA_ASM, PERM_R, msg.sender, inbox);
    if merr != Error::Success {
        return Err(merr);
    }
    let mut spec_buf = [0u8; 96];
    let mut args_buf = [0u8; QBOX_ARGS_MAX];
    unsafe {
        core::ptr::copy_nonoverlapping(
            (APP_VA_ASM + DATA_OFF) as *const u8,
            spec_buf.as_mut_ptr(),
            spec_len,
        );
        if args_len > 0 {
            core::ptr::copy_nonoverlapping(
                (APP_VA_ASM + DATA_OFF + spec_len) as *const u8,
                args_buf.as_mut_ptr(),
                args_len,
            );
        }
    }
    syscall::unmap_block(ASM_PID, APP_VA_ASM);

    let raw_spec = core::str::from_utf8(&spec_buf[..spec_len])
        .map_err(|_| Error::InvalidArg)?
        .trim();
    let (id_part, ver_opt) = match raw_spec.split_once('@') {
        Some((id, ver)) if !ver.is_empty() => (id, Some(ver)),
        Some(_) => return Err(Error::InvalidArg),
        None => (raw_spec, None),
    };
    let (source, name) = parse_package_spec(id_part).ok_or(Error::InvalidArg)?;
    let ws_id = syscall::my_ws_id();
    let catalog = query_unified_catalog(inbox)?;

    let target_slot = if let Some(ver) = ver_opt {
        let (slot, entry) = catalog
            .find_version_for_ws(source, name, ver, ws_id)
            .ok_or(Error::NotFound)?;
        if !entry.is_dynamic() {
            return Err(Error::CapDenied);
        }
        slot
    } else {
        let mut found_dyn: Option<usize> = None;
        let mut has_static = false;
        for (slot, p) in catalog.iter_slots() {
            if p.source == source && p.name == name && p.visible_to(ws_id) {
                if p.is_dynamic() {
                    if found_dyn.is_some() {
                        return Err(Error::InvalidArg);
                    }
                    found_dyn = Some(slot);
                } else {
                    has_static = true;
                }
            }
        }
        match found_dyn {
            Some(s) => s,
            None if has_static => return Err(Error::CapDenied),
            None => return Err(Error::NotFound),
        }
    };

    let entry = catalog.get(target_slot).ok_or(Error::NotFound)?;
    let payload_rev = entry.dyn_payload_rev.ok_or(Error::InvalidArg)?;
    let payload_len = entry.payload_len;
    if payload_len == 0 || payload_len > IMAGE_CAP {
        return Err(Error::InvalidArg);
    }
    let carrier = entry.carrier as u8;
    let caps = entry.caps;
    let was_quarantined = entry.is_quarantined();
    let already_verified = entry.is_verified_dyn();
    let mut trial_hdr = DynPkgInstallHeader::from_spec(
        entry.source,
        entry.name,
        entry.version,
        &entry.p_keys[..entry.p_count],
        &entry.d_keys[..entry.d_count],
        entry.caps,
        u32::MAX,
    )?;
    trial_hdr.payload_len = payload_len as u32;
    let mut trial_hdr_wire = [0u8; DYN_PKG_INSTALL_HDR_LEN];
    trial_hdr.encode(&mut trial_hdr_wire);

    let stage_hpa = try_mm_alloc(BLOCK_VA, inbox)?;
    unsafe {
        core::ptr::copy_nonoverlapping(payload_rev.as_ptr(), BLOCK_VA as *mut u8, 32);
    }
    let creq = unsafe { &mut *SEND.0.get() };
    *creq = Message::new();
    creq.payload[0] = CMD_CHECKOUT;
    creq.payload[4..12].copy_from_slice(&(stage_hpa as u64).to_le_bytes());
    if syscall::ipc_send(ST_PID, creq) != Error::Success {
        mm_free(stage_hpa, inbox);
        return Err(Error::Io);
    }
    let crep = inbox.wait(ST_PID, CMD_CHECKOUT);
    let cerr = u32::from_le_bytes(crep.payload[4..8].try_into().unwrap());
    let clen = u64::from_le_bytes(crep.payload[8..16].try_into().unwrap()) as usize;
    if cerr != ERR_SUCCESS || clen != payload_len {
        mm_free(stage_hpa, inbox);
        return Err(Error::Io);
    }
    unsafe {
        if args_len > 0 {
            core::ptr::copy_nonoverlapping(
                args_buf.as_ptr(),
                (BLOCK_VA + QBOX_ARGS_OFF) as *mut u8,
                args_len,
            );
        }
        core::ptr::write_bytes((BLOCK_VA + QBOX_REPORT_OFF) as *mut u8, 0, QBOX_REPORT_WIRE_LEN);
        core::ptr::copy_nonoverlapping(
            trial_hdr_wire.as_ptr(),
            (BLOCK_VA + QBOX_HDR_OFF) as *mut u8,
            DYN_PKG_INSTALL_HDR_LEN,
        );
    }

    let treq = unsafe { &mut *SEND.0.get() };
    *treq = Message::new();
    treq.payload[0] = CMD_QUARANTINE_TRIAL;
    treq.payload[1] = carrier;
    treq.payload[2] = arg_count;
    treq.payload[4..12].copy_from_slice(&(stage_hpa as u64).to_le_bytes());
    treq.payload[12..16].copy_from_slice(&(args_len as u32).to_le_bytes());
    treq.payload[16..20].copy_from_slice(&(payload_len as u32).to_le_bytes());
    treq.payload[20..24].copy_from_slice(&caps.to_le_bytes());
    treq.payload[24..28].copy_from_slice(&timeout_ms.to_le_bytes());
    if syscall::ipc_send(PM_PID, treq) != Error::Success {
        mm_free(stage_hpa, inbox);
        return Err(Error::Io);
    }
    let trep = inbox.wait(PM_PID, CMD_QUARANTINE_TRIAL);
    let terr = shared::error_from_code(
        u32::from_le_bytes(trep.payload[4..8].try_into().unwrap()) as usize,
    );
    let mut rep_raw = [0u8; QBOX_REPORT_WIRE_LEN];
    unsafe {
        core::ptr::copy_nonoverlapping(
            (BLOCK_VA + QBOX_REPORT_OFF) as *const u8,
            rep_raw.as_mut_ptr(),
            QBOX_REPORT_WIRE_LEN,
        );
    }
    mm_free(stage_hpa, inbox);
    if terr != Error::Success {
        return Err(terr);
    }
    let mut report = QuarantineReport::decode(&rep_raw).ok_or(Error::Io)?;

    if report.is_pass() && report.destroyed() && !already_verified {
        let slot_off = (target_slot - DYN_PKG_SLOT_BASE) as u8;
        let freq = unsafe { &mut *SEND.0.get() };
        *freq = Message::new();
        freq.payload[0] = CMD_DYN_PKG_SET_FLAGS;
        freq.payload[1] = slot_off;
        freq.payload[2] = DYN_PKG_FLAG_VERIFIED;
        if syscall::ipc_send(ST_PID, freq) != Error::Success {
            return Err(Error::Io);
        }
        let frep = inbox.wait(ST_PID, CMD_DYN_PKG_SET_FLAGS);
        let fcode = u32::from_le_bytes(frep.payload[4..8].try_into().unwrap());
        if fcode != ERR_SUCCESS {
            return Err(Error::Io);
        }
        if was_quarantined {
            report.status_bits |= QuarantineReport::FLAG_PROMOTED;
        }
    }

    let werr = mm_map(hpa, APP_VA_ASM, PERM_RW, msg.sender, inbox);
    if werr != Error::Success {
        return Err(werr);
    }
    let encoded = report.encode();
    unsafe {
        core::ptr::copy_nonoverlapping(
            encoded.as_ptr(),
            (APP_VA_ASM + DATA_OFF) as *mut u8,
            QBOX_REPORT_WIRE_LEN,
        );
    }
    syscall::unmap_block(ASM_PID, APP_VA_ASM);
    Ok(target_slot as u32)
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

fn manage_actions(
    catalog: &UnifiedCatalog<'_>,
    msg: &Message,
    inbox: &mut Inbox,
) -> Result<u32, Error> {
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
    catalog: &UnifiedCatalog<'_>,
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

fn restore_packages(
    catalog: &UnifiedCatalog<'_>,
    inbox: &mut Inbox,
) -> Result<ActiveSelection, Error> {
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

fn manage_packages(
    catalog: &UnifiedCatalog<'_>,
    msg: &Message,
    inbox: &mut Inbox,
) -> Result<u32, Error> {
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
    catalog: &UnifiedCatalog<'_>,
    active: ActiveSelection,
    ws_id: u32,
    dest: &mut [u8],
) -> Result<u32, Error> {
    let mut length = 0usize;
    for (slot, p) in catalog.iter_slots() {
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
        if p.is_dynamic() {
            if p.is_quarantined() {
                push_bytes(dest, &mut length, b" [dyn,quarantine]")?;
            } else if p.is_verified_dyn() {
                push_bytes(dest, &mut length, b" [dyn,verified]")?;
            } else {
                push_bytes(dest, &mut length, b" [dyn]")?;
            }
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

fn try_mm_alloc(va: usize, inbox: &mut Inbox) -> Result<usize, Error> {
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_ALLOC;
    req.payload[8..16].copy_from_slice(&(va as u64).to_le_bytes());
    let err = syscall::ipc_send(MM_PID, req);
    if err != Error::Success {
        return Err(err);
    }
    let reply = inbox.wait(MM_PID, CMD_ALLOC);
    let reply_err = u32::from_le_bytes(reply.payload[4..8].try_into().unwrap()) as usize;
    let status = shared::error_from_code(reply_err);
    if status != Error::Success {
        return Err(status);
    }
    Ok(u64::from_le_bytes(reply.payload[16..24].try_into().unwrap()) as usize)
}

fn mm_alloc(inbox: &mut Inbox) -> usize {
    match try_mm_alloc(BLOCK_VA, inbox) {
        Ok(hpa) => hpa,
        Err(_) => {
            putstr("[service-assembler] alloc failed\n");
            loop {}
        }
    }
}

fn mm_free(hpa: usize, inbox: &mut Inbox) {
    let _ = syscall::unmap_block(ASM_PID, BLOCK_VA);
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
                CMD_PKG_LIST
                    | CMD_PKG_APPLY
                    | CMD_PKG_EXPORT
                    | CMD_PKG_ACTION
                    | CMD_PKG_INSTALL
                    | CMD_PKG_UNINSTALL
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
