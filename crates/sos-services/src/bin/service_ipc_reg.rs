//! `service-ipc-reg` —— 用户态 IPC 服务注册、运行时依赖图与类型化指令契约注册表（固定 PID 3）。
//!
//! 职责：
//! - 维护统一键空间名字表（16 槽，4 字节标签 -> `(owner_pid, kind, dependents, typed_ops)`）；
//! - 区分进程级 provider（`KIND_PROC`）与包装配条目 provider（`KIND_ASM_ENTRY`）；
//! - 接收并索引各核心系统服务的类型化指令签名（`CMD_REG_OP` / `CMD_QUERY_SCHEMA`）；
//! - 在进程退出/崩溃时（`CMD_DEREG_PROC`）自动清理名下条目与指令签名并返回依赖者列表供 PM 触发撤出。

#![no_std]
#![no_main]

use core::cell::UnsafeCell;
use core::panic::PanicInfo;

use shared::{Error, Message, HANDLE_RIGHT_GRANT, HANDLE_RIGHT_SEND};
use sos_services::asm_protocol::{
    CMD_ACTIVE_PACKAGES, CMD_APPLY_GRAPH, CMD_BOOT_GRAPH, MAX_ENTRIES, MAX_REALM, REALM_DEFAULT,
};
use sos_services::console::{audit_bytes, audit_str, klog, klog_dec, putdec, putstr};
use sos_services::cordis::{self, PkgDesc, EMPTY_ENTRY};
use sos_services::endpoint::{encode_lookup_reply, LOOKUP_FLAG_GRANT_HANDLE};
use sos_services::package_image::{boot_catalog, ActiveSelection};
use sos_services::pm_protocol::{CMD_INJECT_FAULT, IP_PID, PM_PID};
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::reg_protocol::{
    CMD_BIND_DEP, CMD_DEREG_ASM, CMD_DEREG_PROC, CMD_LOOKUP, CMD_QUERY_SCHEMA, CMD_REGISTER,
    CMD_REGISTER_ASM, CMD_REG_OP, CMD_SET_EXPERIMENTAL, CMD_SHUTDOWN, CMD_UNBIND_DEP, DEP_MAX,
    KIND_ASM_ENTRY, KIND_PROC, NAME_REG, ProviderEntry as Entry,
};
use sos_services::schema::{
    decode_reg_op, encode_call_reply, encode_query_reply, InterfaceChannel, OpcodeSpec, QUERY_CALL,
    REG_OPS, SCHEMA_VERSION,
};
use sos_services::store_protocol::{ASM_PID, CMD_SAVE_PACKAGES, ST_PID};
use sos_services::syscall;

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
#[export_name = "_start"]
pub extern "C" fn __service_entry() -> ! {
    rust_main()
}

const REG_CAP: usize = 32;

struct Regs(UnsafeCell<[Entry; REG_CAP]>);
unsafe impl Sync for Regs {}
static REGS: Regs = Regs(UnsafeCell::new([Entry::EMPTY; REG_CAP]));

struct Graph(UnsafeCell<[cordis::Entry; MAX_ENTRIES]>);
unsafe impl Sync for Graph {}
static GRAPH: Graph = Graph(UnsafeCell::new([EMPTY_ENTRY; MAX_ENTRIES]));

struct RecvBuf(UnsafeCell<Message>);
unsafe impl Sync for RecvBuf {}
static RECV: RecvBuf = RecvBuf(UnsafeCell::new(Message::new()));

struct ReplyBuf(UnsafeCell<Message>);
unsafe impl Sync for ReplyBuf {}
static REPLY: ReplyBuf = ReplyBuf(UnsafeCell::new(Message::new()));

struct U32Cell(UnsafeCell<u32>);
unsafe impl Sync for U32Cell {}
static ALLOW_EXPERIMENTAL: U32Cell = U32Cell(UnsafeCell::new(0));

// 持久提交期间收到的其他注册表请求按到达顺序在提交后处理。
struct Inbox {
    pending: [Message; 32],
    len: usize,
}

impl Inbox {
    fn receive(&mut self, msg: &mut Message) -> bool {
        if self.len == 0 {
            return syscall::ipc_recv(msg) == Error::Success;
        }
        *msg = self.pending[0];
        self.pending.copy_within(1..self.len, 0);
        self.len -= 1;
        true
    }

    fn persist(&mut self, sel: ActiveSelection) -> Result<(), Error> {
        let mut msg = Message::new();
        msg.payload[0] = CMD_SAVE_PACKAGES;
        msg.payload[8..16].copy_from_slice(&sel.to_u64().to_le_bytes());
        let err = syscall::ipc_send(ST_PID, &msg);
        if err != Error::Success {
            return Err(err);
        }
        loop {
            if syscall::ipc_recv(&mut msg) != Error::Success {
                continue;
            }
            if msg.sender as usize == ST_PID && msg.payload[0] == CMD_SAVE_PACKAGES {
                let code = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap());
                return if code == 0 { Ok(()) } else { Err(shared::error_from_code(code as usize)) };
            }
            if let Some(slot) = self.pending.get_mut(self.len) {
                *slot = msg;
                self.len += 1;
            } else {
                reply_to(msg.sender as usize, msg.payload[0], Error::QueueFull, 0, 0);
            }
        }
    }
}

#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    seed_self_schema();
    klog("[service-ipc-reg] ready (typed schema registry)\n");
    let mut inbox = Inbox { pending: [Message::new(); 32], len: 0 };
    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        if !inbox.receive(msg) {
            continue;
        }
        if msg.payload[0] == CMD_SHUTDOWN {
            if msg.sender as usize != PM_PID {
                reply(CMD_SHUTDOWN, Error::CapDenied, 0, 0);
                continue;
            }
            let mut req = Message::new();
            req.payload[0] = CMD_EXIT_REQUEST;
            let _ = syscall::ipc_send(PM_PID, &req);
            wait_exit_approval(&mut inbox);
        }
        dispatch(msg, &mut inbox);
    }
}

fn seed_self_schema() {
    let regs = unsafe { &mut *REGS.0.get() };
    Entry::update(regs, NAME_REG, IP_PID as u32, KIND_PROC, |e| {
        publish_ops(e, SCHEMA_VERSION, REG_OPS)
    }).unwrap();
}

fn dispatch(msg: &Message, inbox: &mut Inbox) {
    match msg.payload[0] {
        CMD_INJECT_FAULT if msg.sender as usize == PM_PID => unsafe {
            let _ = core::ptr::read_volatile(shared::USER_STACK_GUARD_VA as *const u8);
        },
        CMD_ACTIVE_PACKAGES => {
            let active = cordis::active_selection(unsafe { &*GRAPH.0.get() });
            reply(CMD_ACTIVE_PACKAGES, Error::Success, active.to_u64(), 0);
        }
        CMD_BOOT_GRAPH | CMD_APPLY_GRAPH => {
            let cmd = msg.payload[0];
            let sel = ActiveSelection::from_u64(u64::from_le_bytes(
                msg.payload[8..16].try_into().unwrap(),
            ));
            let result = if msg.sender as usize == ASM_PID
                || (cmd == CMD_BOOT_GRAPH && msg.sender as usize == PM_PID)
            {
                apply_selection(sel, cmd == CMD_APPLY_GRAPH, inbox)
            } else {
                Err(Error::CapDenied)
            };
            match result {
                Ok(active) => reply(cmd, Error::Success, active.to_u64(), 0),
                Err(err) => reply(cmd, err, 0, 0),
            }
        }
        CMD_REGISTER | CMD_REGISTER_ASM => handle_register(msg),
        CMD_LOOKUP => handle_lookup(msg),
        CMD_DEREG_ASM => handle_dereg_asm(msg),
        CMD_DEREG_PROC => handle_dereg_proc(msg),
        CMD_BIND_DEP | CMD_UNBIND_DEP => handle_bind_dep(msg),
        CMD_REG_OP => handle_reg_op(msg),
        CMD_QUERY_SCHEMA => handle_query_schema(msg),
        CMD_SET_EXPERIMENTAL => handle_set_experimental(msg),
        other => {
            klog("[service-ipc-reg] unknown command ");
            klog_dec(other as usize);
            klog("\n");
        }
    }
}

fn apply_selection(
    sel: ActiveSelection,
    strict: bool,
    inbox: &mut Inbox,
) -> Result<ActiveSelection, Error> {
    let ws_id = syscall::my_ws_id();
    let catalog = boot_catalog().ok_or(Error::InvalidArg)?;
    catalog.validate_selection(sel, ws_id)?;
    let mut desired = [PkgDesc::default(); MAX_ENTRIES];
    let mut n = 0;
    for (slot, realm) in sel.iter() {
        let p = catalog.get(slot).ok_or(Error::InvalidArg)?;
        desired[n] = PkgDesc {
            name: catalog
                .stable_name_id(p.source, p.name)
                .ok_or(Error::InvalidArg)?,
            slot: slot as u8,
            realm,
            pkg_rev: p.revision,
            p_keys: p.p_keys,
            p_count: p.p_count,
            d_keys: p.d_keys,
            d_count: p.d_count,
        };
        n += 1;
    }
    // 磁盘确认前，两张新表都只在当前调用内可见。
    unsafe {
        cordis::publish_graph(
            &mut *GRAPH.0.get(),
            &mut *REGS.0.get(),
            &desired[..n],
            strict,
            |active| if strict { inbox.persist(active) } else { Ok(()) },
        )
    }
}

fn wait_exit_approval(inbox: &mut Inbox) -> ! {
    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        if !inbox.receive(msg) {
            continue;
        }
        if msg.sender as usize == PM_PID && msg.payload[0] == CMD_EXIT_REQUEST {
            syscall::process_exit();
        }
        if msg.payload[0] == CMD_SHUTDOWN {
            if msg.sender as usize != PM_PID {
                reply(CMD_SHUTDOWN, Error::CapDenied, 0, 0);
            }
            continue;
        }
        dispatch(msg, inbox);
    }
}

fn handle_register(msg: &Message) {
    let name = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap());
    let cmd = msg.payload[0];
    let (owner, kind, realm) = if cmd == CMD_REGISTER_ASM {
        if msg.sender as usize != ASM_PID {
            reply(cmd, Error::CapDenied, 0, 0);
            return;
        }
        let raw_realm = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap());
        let realm = if raw_realm == 0 { REALM_DEFAULT } else { raw_realm };
        if !(REALM_DEFAULT..=MAX_REALM).contains(&realm) {
            reply(cmd, Error::InvalidArg, 0, 0);
            return;
        }
        (msg.sender, KIND_ASM_ENTRY, realm)
    } else {
        let req_owner = u32::from_le_bytes(msg.payload[8..12].try_into().unwrap());
        if req_owner == 0 || (req_owner != msg.sender && msg.sender as usize != PM_PID) {
            reply(cmd, Error::CapDenied, 0, 0);
            return;
        }
        (req_owner, KIND_PROC, 0)
    };
    let regs = unsafe { &mut *REGS.0.get() };
    let err = Entry::update_in_realm(regs, name, realm, owner, kind, |e| {
        if kind == KIND_PROC {
            let _ = ensure_proc_handle(e)?;
        }
        Ok(())
    })
    .err()
    .unwrap_or(Error::Success);
    reply(cmd, err, 0, 0);
}

fn handle_reg_op(msg: &Message) {
    let Some((name, owner, version, want_reply, count, specs)) = decode_reg_op(&msg.payload) else {
        if msg.payload[3] != 0 {
            reply(CMD_REG_OP, Error::InvalidArg, 0, 0);
        }
        return;
    };
    let regs = unsafe { &mut *REGS.0.get() };
    let result = if owner == 0 || (owner != msg.sender && msg.sender as usize != PM_PID) {
        Err(Error::CapDenied)
    } else {
        Entry::update(regs, name, owner, KIND_PROC, |entry| {
            publish_ops(entry, version, &specs[..count])
        })
    };
    if want_reply {
        reply(CMD_REG_OP, result.err().unwrap_or(Error::Success), 0, 0);
    }
}

fn ensure_proc_handle(entry: &mut Entry) -> Result<usize, Error> {
    if let Some(h) = entry.call_handle {
        if syscall::handle_send(h, core::ptr::null()) != Error::InvalidPid {
            return Ok(h);
        }
        let _ = syscall::handle_drop(h);
        entry.call_handle = None;
    }
    let (err, slot) =
        syscall::handle_mint(entry.owner as usize, HANDLE_RIGHT_SEND | HANDLE_RIGHT_GRANT);
    if err != Error::Success {
        return Err(err);
    }
    entry.call_handle = Some(slot);
    Ok(slot)
}

fn publish_ops(entry: &mut Entry, version: u8, specs: &[OpcodeSpec]) -> Result<(), Error> {
    entry.set_ops(specs)?;
    let _ = ensure_proc_handle(entry)?;
    entry.schema_ver = version;
    Ok(())
}

fn handle_query_schema(msg: &Message) {
    if msg.payload[3] == QUERY_CALL {
        let name = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap());
        let mnem = msg.payload[8..12].try_into().unwrap();
        let binding = bind_call(name, mnem, msg.sender as usize);
        let response = unsafe { &mut *REPLY.0.get() };
        encode_call_reply(&mut response.payload, binding);
        let _ = syscall::ipc_send(msg.sender as usize, response);
        return;
    }
    let svc_idx = msg.payload[1] as usize;
    let op_off = msg.payload[2] as usize;
    let sender = msg.sender as usize;
    let reply_msg = unsafe { &mut *REPLY.0.get() };
    unsafe {
        let regs = &*REGS.0.get();
        let total = regs.iter().filter(|e| e.used && e.op_count > 0).count() as u8;
        let found = regs
            .iter()
            .filter(|e| e.used && e.op_count > 0)
            .nth(svc_idx);
        if let Some(e) = found {
            let count = e.op_count as usize;
            let slice = if op_off < count {
                let end = (op_off + 2).min(count);
                &e.ops[op_off..end]
            } else {
                &[]
            };
            encode_query_reply(
                &mut reply_msg.payload,
                total,
                e.name,
                e.owner,
                e.schema_ver,
                e.op_count,
                slice,
            );
        } else {
            encode_query_reply(&mut reply_msg.payload, total, 0, 0, 0, 0, &[]);
        }
    }
    let _ = syscall::ipc_send(sender, reply_msg);
}

fn audit_trimmed_tag(bytes: &[u8; 4]) {
    let mut end = 4usize;
    while end > 0 && (bytes[end - 1] == b' ' || bytes[end - 1] == 0) {
        end -= 1;
    }
    audit_bytes(&bytes[..end]);
}

fn handle_set_experimental(msg: &Message) {
    if msg.sender as usize != PM_PID {
        reply(CMD_SET_EXPERIMENTAL, Error::CapDenied, 0, 0);
        return;
    }
    let val = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap());
    if val > 1 {
        reply(CMD_SET_EXPERIMENTAL, Error::InvalidArg, 0, 0);
        return;
    }
    unsafe { *ALLOW_EXPERIMENTAL.0.get() = val };
    reply(CMD_SET_EXPERIMENTAL, Error::Success, u64::from(val), 0);
}

fn bind_call(name: u32, mnem: [u8; 4], caller: usize) -> Result<(u32, usize, OpcodeSpec), Error> {
    let regs = unsafe { &mut *REGS.0.get() };
    let entry = regs.iter().find(|e| e.used && e.name == name && e.schema_ver == SCHEMA_VERSION)
        .ok_or(Error::NotFound)?;
    let spec = *entry.ops[..entry.op_count as usize].iter()
        .find(|s| s.mnem == mnem && s.text_callable()).ok_or(Error::NotFound)?;
    match spec.channel() {
        InterfaceChannel::Stable => {}
        InterfaceChannel::Deprecated => {
            audit_str("[service-ipc-reg][deprecated] ");
            audit_trimmed_tag(&name.to_le_bytes());
            audit_str(".");
            audit_trimmed_tag(&mnem);
            audit_str(" is deprecated\n");
        }
        InterfaceChannel::Experimental => {
            let allowed = unsafe { *ALLOW_EXPERIMENTAL.0.get() != 0 };
            if !allowed {
                audit_str("[service-ipc-reg][experimental] ");
                audit_trimmed_tag(&name.to_le_bytes());
                audit_str(".");
                audit_trimmed_tag(&mnem);
                audit_str(" blocked (policy off)\n");
                return Err(Error::CapDenied);
            }
        }
    }
    let owner = entry.owner;
    let handle = entry.call_handle.ok_or(Error::InvalidPid)?;
    let (err, slot) = syscall::handle_grant(handle, caller, HANDLE_RIGHT_SEND);
    if err != Error::Success {
        // 一个提供者可登记多个名字；同权限的 mint 会返回同一槽号。
        if err == Error::InvalidPid && syscall::handle_send(handle, core::ptr::null()) == Error::InvalidPid {
            for entry in regs.iter_mut().filter(|e| e.call_handle == Some(handle)) {
                entry.call_handle = None;
            }
        }
        return Err(err);
    }
    Ok((owner, slot, spec))
}

fn handle_dereg_asm(msg: &Message) {
    let name = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap());
    let raw_realm = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap());
    let realm = if raw_realm == 0 { REALM_DEFAULT } else { raw_realm };
    let regs = unsafe { &mut *REGS.0.get() };
    let err = Entry::remove_asm_in_realm(regs, name, realm, msg.sender)
        .err()
        .unwrap_or(Error::Success);
    reply(CMD_DEREG_ASM, err, 0, 0);
}

fn handle_dereg_proc(msg: &Message) {
    if msg.sender as usize != PM_PID {
        reply(CMD_DEREG_PROC, Error::CapDenied, 0, 0);
        return;
    }
    let pid = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap());
    let mut entry_count = 0usize;
    let mut deps = [0u32; DEP_MAX];
    let mut dep_count = 0usize;
    unsafe {
        let regs = &mut *REGS.0.get();
        for e in regs.iter_mut() {
            if e.used && e.owner == pid {
                for i in 0..e.dep_count as usize {
                    let dep = e.deps[i];
                    if !deps[..dep_count].contains(&dep) && dep_count < DEP_MAX {
                        deps[dep_count] = dep;
                        dep_count += 1;
                    }
                }
                if let Some(handle) = e.call_handle {
                    let _ = syscall::handle_drop(handle);
                }
                *e = Entry::EMPTY;
                entry_count += 1;
            }
        }
        for e in regs.iter_mut() {
            if e.used {
                let mut w = 0usize;
                for r in 0..e.dep_count as usize {
                    if e.deps[r] != pid {
                        e.deps[w] = e.deps[r];
                        w += 1;
                    }
                }
                e.dep_count = w as u32;
            }
        }
        let entries = &mut *GRAPH.0.get();
        if pid as usize == ASM_PID {
            *entries = [EMPTY_ENTRY; MAX_ENTRIES];
        } else {
            cordis::withdraw_registered(entries, regs, pid as usize);
        }
    }
    let sender = unsafe { (&*RECV.0.get()).sender as usize };
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_DEREG_PROC;
    reply.payload[4..8].copy_from_slice(&(Error::Success as u32).to_le_bytes());
    reply.payload[8..12].copy_from_slice(&(entry_count as u32).to_le_bytes());
    reply.payload[12..16].copy_from_slice(&(dep_count as u32).to_le_bytes());
    for (i, dep) in deps.iter().enumerate() {
        let off = 16 + i * 4;
        reply.payload[off..off + 4].copy_from_slice(&dep.to_le_bytes());
    }
    let _ = syscall::ipc_send(sender, reply);
}

fn handle_bind_dep(msg: &Message) {
    let name = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap());
    let dep = u32::from_le_bytes(msg.payload[8..12].try_into().unwrap());
    let command = msg.payload[0];
    if dep != msg.sender {
        reply(command, Error::CapDenied, 0, 0);
        return;
    }
    unsafe {
        let regs = &mut *REGS.0.get();
        for e in regs.iter_mut() {
            if e.used && e.name == name {
                if command == CMD_UNBIND_DEP {
                    e.unbind(dep);
                    reply(command, Error::Success, 0, 0);
                } else {
                    reply(command, e.bind(dep).err().unwrap_or(Error::Success), 0, 0);
                }
                return;
            }
        }
    }
    reply(command, Error::NotFound, 0, 0);
}

fn reply_lookup(sender: usize, err: Error, owner: u32, kind: u32, delegated_slot: Option<usize>) {
    let rep = unsafe { &mut *REPLY.0.get() };
    *rep = Message::new();
    encode_lookup_reply(&mut rep.payload, err, owner, kind, delegated_slot);
    let _ = syscall::ipc_send(sender, rep);
}

fn handle_lookup(msg: &Message) {
    let sender = msg.sender as usize;
    let want_handle = (msg.payload[1] & LOOKUP_FLAG_GRANT_HANDLE) != 0;
    let name = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap());
    unsafe {
        let regs = &mut *REGS.0.get();
        // 系统进程服务优先，其次返回默认主 Realm (@1) 装配条目。
        if let Some(idx) = regs
            .iter()
            .position(|e| e.used && e.name == name && e.kind == KIND_PROC)
        {
            let owner = regs[idx].owner;
            let kind = regs[idx].kind;
            if !want_handle {
                reply_lookup(sender, Error::Success, owner, kind, None);
                return;
            }
            let handle = match ensure_proc_handle(&mut regs[idx]) {
                Ok(h) => h,
                Err(err) => {
                    reply_lookup(sender, err, 0, 0, None);
                    return;
                }
            };
            let (mut gerr, mut dst_slot) =
                syscall::handle_grant(handle, sender, HANDLE_RIGHT_SEND);
            if gerr == Error::InvalidPid {
                for e in regs.iter_mut().filter(|e| e.call_handle == Some(handle)) {
                    e.call_handle = None;
                }
                let _ = syscall::handle_drop(handle);
                if let Ok(fresh) = ensure_proc_handle(&mut regs[idx]) {
                    (gerr, dst_slot) = syscall::handle_grant(fresh, sender, HANDLE_RIGHT_SEND);
                }
            }
            if gerr == Error::Success {
                reply_lookup(sender, Error::Success, owner, kind, Some(dst_slot));
            } else {
                reply_lookup(sender, gerr, 0, 0, None);
            }
            return;
        }
        if let Some(e) = regs.iter().find(|e| {
            e.used && e.name == name && e.kind == KIND_ASM_ENTRY && e.realm == REALM_DEFAULT
        }) {
            reply_lookup(sender, Error::Success, e.owner, e.kind, None);
            return;
        }
    }
    reply_lookup(sender, Error::NotFound, 0, 0, None);
}

fn reply(cmd: u8, err: Error, val: u64, kind: usize) {
    let sender = unsafe { (&*RECV.0.get()).sender as usize };
    reply_to(sender, cmd, err, val, kind);
}

fn reply_to(sender: usize, cmd: u8, err: Error, val: u64, kind: usize) {
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = cmd;
    reply.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&val.to_le_bytes());
    reply.payload[16..20].copy_from_slice(&(kind as u32).to_le_bytes());
    let _ = syscall::ipc_send(sender, reply);
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[service-ipc-reg] PANIC: ");
    if let Some(loc) = info.location() {
        putstr(loc.file());
        putstr(":");
        putdec(loc.line() as usize);
    }
    putstr("\n");
    loop {}
}
