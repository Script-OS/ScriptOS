//! `service-ipc-reg` —— 用户态 IPC 服务注册、运行时依赖图、动态命令视图与类型化指令契约注册表（固定 PID 3）。
//!
//! 职责：
//! - 维护统一键空间名字表（32 槽，4 字节标签 -> `(owner_pid, kind, dependents, typed_ops)`）；
//! - 区分进程级 provider（`KIND_PROC`）与包装配条目 provider（`KIND_ASM_ENTRY`）；
//! - 接收并索引各核心系统服务的类型化指令签名（`CMD_REG_OP` / `CMD_QUERY_SCHEMA`），并在具名调用点执行 `CAP` 作用域鉴权；
//! - 维护 `ADR-T3` 动态命令视图 `ActionView`（`CMD_ACTION_SET` / `CMD_ACTION_QUERY`）及 `ADR-T2` `/deps` 直接依赖查询（`CMD_QUERY_PKG_DEPS`）；
//! - 在进程退出/崩溃时（`CMD_DEREG_PROC`）自动清理名下条目与指令签名并返回依赖者列表供 PM 触发撤出。

#![no_std]
#![no_main]

use core::cell::UnsafeCell;
use core::panic::PanicInfo;

use shared::{Error, Message, HANDLE_RIGHT_GRANT, HANDLE_RIGHT_SEND};
use sos_services::action_view::{
    decode_action_mutation, decode_pkg_deps_req, encode_action_query_reply, encode_pkg_deps_reply,
    ActionEntry, ActionMutation, ActionName, ActionTarget, ActionView, DepAlias, ResolvedDep,
    ACTION_NAME_MAX, ACTION_QRY_BY_INDEX, ACTION_QRY_BY_NAME,
};
use sos_services::asm_protocol::{
    CMD_ACTIVE_PACKAGES, CMD_APPLY_GRAPH, CMD_BOOT_GRAPH, MAX_ENTRIES, MAX_KEYS, MAX_REALM,
    REALM_DEFAULT,
};
use sos_services::blk_protocol::{BLK_PID, NAME_BLK};
use sos_services::cap_protocol::{CAP_IPC_USE, CMD_CAP_QUERY_SCOPED};
use sos_services::console::{audit_bytes, audit_str, klog, klog_dec, putdec, putstr};
use sos_services::cordis::{self, PkgDesc, EMPTY_ENTRY};
use sos_services::endpoint::{encode_lookup_reply, LOOKUP_FLAG_GRANT_HANDLE};
use sos_services::grant::{decode_scoped_query_reply, encode_scoped_query_req, QueryScope};
use sos_services::net_protocol::{NAME_NET, NET_PID};
use sos_services::package_image::{boot_catalog, ActiveSelection, DynPkgTable, UnifiedCatalog};
use sos_services::pm_protocol::{CMD_INJECT_FAULT, IP_PID, MM_PID, PM_PID};
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::reg_protocol::{
    CMD_ACTION_QUERY, CMD_ACTION_SET, CMD_BIND_DEP, CMD_DEREG_ASM, CMD_DEREG_PROC, CMD_LOOKUP,
    CMD_QUERY_PKG_DEPS, CMD_QUERY_SCHEMA, CMD_REGISTER, CMD_REGISTER_ASM, CMD_REG_OP,
    CMD_SET_EXPERIMENTAL, CMD_SHUTDOWN, CMD_UNBIND_DEP, CMD_VALIDATE_GRAPH, DEP_MAX,
    KIND_ASM_ENTRY, KIND_PROC, NAME_MM, NAME_PM, NAME_REG, ProviderEntry as Entry,
};
use sos_services::schema::{
    decode_reg_op, encode_call_reply, encode_query_reply, InterfaceChannel, OpcodeSpec, QUERY_CALL,
    REG_OPS, SCHEMA_VERSION,
};
use sos_services::shell_protocol::SHELL_PID;
use sos_services::store_protocol::{ASM_PID, CMD_SAVE_PACKAGES, NAME_STOR, ST_PID};
use sos_services::vfs_protocol::{NAME_VFS, VFS_PID};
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

struct ActionsCell(UnsafeCell<ActionView>);
unsafe impl Sync for ActionsCell {}
static ACTIONS: ActionsCell = ActionsCell(UnsafeCell::new(ActionView::new()));

struct RecvBuf(UnsafeCell<Message>);
unsafe impl Sync for RecvBuf {}
static RECV: RecvBuf = RecvBuf(UnsafeCell::new(Message::new()));

struct ReplyBuf(UnsafeCell<Message>);
unsafe impl Sync for ReplyBuf {}
static REPLY: ReplyBuf = ReplyBuf(UnsafeCell::new(Message::new()));

struct U32Cell(UnsafeCell<u32>);
unsafe impl Sync for U32Cell {}
static ALLOW_EXPERIMENTAL: U32Cell = U32Cell(UnsafeCell::new(0));

// 持久提交或能力查询期间收到的其他注册表请求按到达顺序缓存并在返回后依次处理。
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

    fn wait_peer(&mut self, peer: usize, cmd: u8) -> Result<Message, Error> {
        let mut msg = Message::new();
        loop {
            if syscall::ipc_recv(&mut msg) != Error::Success {
                continue;
            }
            if msg.sender as usize == peer && msg.payload[0] == cmd {
                return Ok(msg);
            }
            if let Some(slot) = self.pending.get_mut(self.len) {
                *slot = msg;
                self.len += 1;
            } else {
                reply_to(msg.sender as usize, msg.payload[0], Error::QueueFull, 0, 0);
            }
        }
    }

    fn persist(&mut self, sel: ActiveSelection) -> Result<(), Error> {
        let mut msg = Message::new();
        msg.payload[0] = CMD_SAVE_PACKAGES;
        msg.payload[8..16].copy_from_slice(&sel.to_u64().to_le_bytes());
        let err = syscall::ipc_send(ST_PID, &msg);
        if err != Error::Success {
            return Err(err);
        }
        let rep = self.wait_peer(ST_PID, CMD_SAVE_PACKAGES)?;
        let code = u32::from_le_bytes(rep.payload[4..8].try_into().unwrap());
        if code == 0 {
            Ok(())
        } else {
            Err(shared::error_from_code(code as usize))
        }
    }

    fn query_unified_catalog(&mut self) -> Result<UnifiedCatalog<'static>, Error> {
        let boot = boot_catalog().filter(|c| c.verify());
        if boot.is_none() {
            return Err(Error::InvalidArg);
        }
        let dyn_table = DynPkgTable::query_with(|req| {
            if syscall::ipc_send(ST_PID, req) != Error::Success {
                return None;
            }
            self.wait_peer(ST_PID, req.payload[0]).ok()
        });
        Ok(UnifiedCatalog::new(boot, dyn_table))
    }

    fn query_pm_service_cap(&mut self, caller: usize, rights: u32, tag: [u8; 4]) -> Result<(), Error> {
        let mut req = Message::new();
        encode_scoped_query_req(
            &mut req.payload,
            caller as u16,
            rights,
            &QueryScope::ServiceTag(tag),
        );
        let err = syscall::ipc_send(PM_PID, &req);
        if err != Error::Success {
            return Err(err);
        }
        let rep = self.wait_peer(PM_PID, CMD_CAP_QUERY_SCOPED)?;
        decode_scoped_query_reply(&rep.payload).map(|_| ())
    }

    fn authorize_dynamic_provider_reg(&mut self, caller: usize) -> Result<(), Error> {
        let mut req = Message::new();
        encode_scoped_query_req(
            &mut req.payload,
            caller as u16,
            CAP_IPC_USE,
            &QueryScope::ServiceTag(NAME_REG.to_le_bytes()),
        );
        let err = syscall::ipc_send(PM_PID, &req);
        if err != Error::Success {
            return Err(err);
        }
        let rep = self.wait_peer(PM_PID, CMD_CAP_QUERY_SCOPED)?;
        let info = decode_scoped_query_reply(&rep.payload)?;
        if info.principal.is_package_context() {
            return Err(Error::CapDenied);
        }
        Ok(())
    }
}

#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    seed_self_schema();
    klog("[service-ipc-reg] ready (typed schema registry)\n");
    let mut inbox = Inbox {
        pending: [Message::new(); 32],
        len: 0,
    };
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
        let copy = *msg;
        dispatch(&copy, &mut inbox);
    }
}

fn seed_self_schema() {
    let regs = unsafe { &mut *REGS.0.get() };
    Entry::update(regs, NAME_REG, IP_PID as u32, KIND_PROC, |e| {
        publish_ops(e, SCHEMA_VERSION, REG_OPS)
    })
    .unwrap();
}

fn dispatch(msg: &Message, inbox: &mut Inbox) {
    let sender = msg.sender as usize;
    match msg.payload[0] {
        CMD_INJECT_FAULT if sender == PM_PID => unsafe {
            let _ = core::ptr::read_volatile(shared::USER_STACK_GUARD_VA as *const u8);
        },
        CMD_ACTIVE_PACKAGES => {
            let active = cordis::active_selection(unsafe { &*GRAPH.0.get() });
            reply_to(sender, CMD_ACTIVE_PACKAGES, Error::Success, active.to_u64(), 0);
        }
        CMD_BOOT_GRAPH | CMD_APPLY_GRAPH => {
            let cmd = msg.payload[0];
            let sel = ActiveSelection::from_u64(u64::from_le_bytes(
                msg.payload[8..16].try_into().unwrap(),
            ));
            let result = if sender == ASM_PID || (cmd == CMD_BOOT_GRAPH && sender == PM_PID) {
                apply_selection(sel, cmd == CMD_APPLY_GRAPH, inbox)
            } else {
                Err(Error::CapDenied)
            };
            match result {
                Ok(active) => reply_to(sender, cmd, Error::Success, active.to_u64(), 0),
                Err(err) => reply_to(sender, cmd, err, 0, 0),
            }
        }
        CMD_REGISTER | CMD_REGISTER_ASM => handle_register(msg, inbox),
        CMD_LOOKUP => handle_lookup(msg),
        CMD_DEREG_ASM => handle_dereg_asm(msg),
        CMD_DEREG_PROC => handle_dereg_proc(msg),
        CMD_BIND_DEP | CMD_UNBIND_DEP => handle_bind_dep(msg),
        CMD_REG_OP => handle_reg_op(msg, inbox),
        CMD_QUERY_SCHEMA => handle_query_schema(msg, inbox),
        CMD_SET_EXPERIMENTAL => handle_set_experimental(msg),
        CMD_ACTION_SET => handle_action_set(msg),
        CMD_ACTION_QUERY => handle_action_query(msg),
        CMD_QUERY_PKG_DEPS => handle_query_pkg_deps(msg),
        CMD_VALIDATE_GRAPH => handle_validate_graph(msg, inbox),
        other => {
            klog("[service-ipc-reg] unknown command ");
            klog_dec(other as usize);
            klog("\n");
        }
    }
}

fn build_desired_descs(
    sel: ActiveSelection,
    inbox: &mut Inbox,
) -> Result<(usize, [PkgDesc; MAX_ENTRIES]), Error> {
    let ws_id = syscall::my_ws_id();
    let catalog = inbox.query_unified_catalog()?;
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
    Ok((n, desired))
}

fn apply_selection(
    sel: ActiveSelection,
    strict: bool,
    inbox: &mut Inbox,
) -> Result<ActiveSelection, Error> {
    let (n, desired) = build_desired_descs(sel, inbox)?;
    // 磁盘确认前，两张新表都只在当前调用内可见。
    let active = unsafe {
        cordis::publish_graph(
            &mut *GRAPH.0.get(),
            &mut *REGS.0.get(),
            &desired[..n],
            strict,
            |active| if strict { inbox.persist(active) } else { Ok(()) },
        )?
    };
    unsafe {
        (&mut *ACTIONS.0.get()).retain_active_packages(active);
    }
    Ok(active)
}

fn handle_validate_graph(msg: &Message, inbox: &mut Inbox) {
    let sender = msg.sender as usize;
    if sender != PM_PID {
        reply_to(sender, CMD_VALIDATE_GRAPH, Error::CapDenied, 0, 0);
        return;
    }
    let sel = ActiveSelection::from_u64(u64::from_le_bytes(
        msg.payload[8..16].try_into().unwrap(),
    ));
    let result = build_desired_descs(sel, inbox).and_then(|(n, desired)| {
        let mut scratch_entries = [EMPTY_ENTRY; MAX_ENTRIES];
        let mut scratch_regs = [Entry::EMPTY; REG_CAP];
        unsafe {
            let live_regs = &*REGS.0.get();
            for (dst, src) in scratch_regs.iter_mut().zip(live_regs.iter()) {
                if src.used && src.kind == KIND_PROC {
                    *dst = *src;
                    dst.deps = [0; DEP_MAX];
                    dst.dep_count = 0;
                }
            }
        }
        cordis::publish_graph(
            &mut scratch_entries,
            &mut scratch_regs,
            &desired[..n],
            true,
            |_| Ok(()),
        )
    });
    match result {
        Ok(active) => reply_to(sender, CMD_VALIDATE_GRAPH, Error::Success, active.to_u64(), 0),
        Err(err) => reply_to(sender, CMD_VALIDATE_GRAPH, err, 0, 0),
    }
}

fn handle_action_set(msg: &Message) {
    let sender = msg.sender as usize;
    if sender != ASM_PID && sender != PM_PID {
        reply_to(sender, CMD_ACTION_SET, Error::CapDenied, 0, 0);
        return;
    }
    let result = decode_action_mutation(&msg.payload, CMD_ACTION_SET).and_then(|m| unsafe {
        let actions = &mut *ACTIONS.0.get();
        match m {
            ActionMutation::BindRpc { name, iface, op } => {
                let regs = &*REGS.0.get();
                let exists = regs
                    .iter()
                    .find(|e| {
                        e.used
                            && e.kind == KIND_PROC
                            && e.name == iface.to_u32_le()
                            && e.schema_ver == SCHEMA_VERSION
                    })
                    .is_some_and(|e| {
                        e.ops[..e.op_count as usize]
                            .iter()
                            .any(|s| s.mnem == op.raw_bytes() && s.text_callable())
                    });
                if !exists {
                    return Err(Error::NotFound);
                }
                actions.bind(name, ActionTarget::TypedRpc { iface, op })?;
                Ok(actions.len() as u64)
            }
            ActionMutation::BindPkg { name, slot, realm } => {
                let active = cordis::active_selection(&*GRAPH.0.get());
                if !active.contains(slot as usize, u32::from(realm)) {
                    return Err(Error::NotFound);
                }
                actions.bind(name, ActionTarget::Package { slot, realm })?;
                Ok(actions.len() as u64)
            }
            ActionMutation::Unbind { name } => {
                actions.unbind(&name)?;
                Ok(actions.len() as u64)
            }
            ActionMutation::Clear => {
                let cleared = actions.clear();
                Ok(cleared as u64)
            }
        }
    });
    match result {
        Ok(val) => reply_to(sender, CMD_ACTION_SET, Error::Success, val, 0),
        Err(err) => reply_to(sender, CMD_ACTION_SET, err, 0, 0),
    }
}

fn handle_action_query(msg: &Message) {
    let sender = msg.sender as usize;
    let rep = unsafe { &mut *REPLY.0.get() };
    let actions = unsafe { &*ACTIONS.0.get() };
    let total = actions.len() as u8;
    match msg.payload[1] {
        ACTION_QRY_BY_NAME => {
            let nlen = msg.payload[2] as usize;
            if nlen == 0 || nlen > ACTION_NAME_MAX {
                encode_action_query_reply(&mut rep.payload, CMD_ACTION_QUERY, Error::InvalidArg, total, None);
            } else {
                let raw = &msg.payload[16..16 + nlen];
                let entry = ActionName::parse(raw)
                    .ok()
                    .and_then(|name| actions.lookup(raw).map(|target| ActionEntry { name, target }));
                encode_action_query_reply(
                    &mut rep.payload,
                    CMD_ACTION_QUERY,
                    Error::Success,
                    total,
                    entry.as_ref(),
                );
            }
        }
        ACTION_QRY_BY_INDEX => {
            let idx = msg.payload[2] as usize;
            let entry = actions.nth(idx);
            encode_action_query_reply(
                &mut rep.payload,
                CMD_ACTION_QUERY,
                Error::Success,
                total,
                entry.as_ref(),
            );
        }
        _ => {
            encode_action_query_reply(&mut rep.payload, CMD_ACTION_QUERY, Error::InvalidArg, total, None);
        }
    }
    let _ = syscall::ipc_send(sender, rep);
}

fn handle_query_pkg_deps(msg: &Message) {
    let sender = msg.sender as usize;
    let rep = unsafe { &mut *REPLY.0.get() };
    let Ok((slot, realm)) = decode_pkg_deps_req(&msg.payload, CMD_QUERY_PKG_DEPS) else {
        encode_pkg_deps_reply(&mut rep.payload, CMD_QUERY_PKG_DEPS, Error::InvalidArg, &[]);
        let _ = syscall::ipc_send(sender, rep);
        return;
    };
    let graph = unsafe { &*GRAPH.0.get() };
    let Some(entry) = graph.iter().find(|e| {
        e.present && !e.failed && !e.inactive && e.slot == slot && e.realm == u32::from(realm)
    }) else {
        encode_pkg_deps_reply(&mut rep.payload, CMD_QUERY_PKG_DEPS, Error::NotFound, &[]);
        let _ = syscall::ipc_send(sender, rep);
        return;
    };
    let mut deps = [ResolvedDep::default(); MAX_KEYS];
    let mut count = 0usize;
    for b in entry.bind[..entry.d_count].iter().filter(|b| b.used) {
        if b.kind == KIND_PROC {
            deps[count] = ResolvedDep {
                alias: DepAlias::from_u32_le(b.d_key),
                provider_realm: 0,
                target_id: b.pid as u8,
            };
            count += 1;
        } else if let Some(prov) = graph.iter().find(|p| {
            p.present
                && !p.failed
                && !p.inactive
                && p.name == b.provider
                && p.realm == b.provider_realm
        }) {
            deps[count] = ResolvedDep {
                alias: DepAlias::from_u32_le(b.d_key),
                provider_realm: b.provider_realm as u8,
                target_id: prov.slot,
            };
            count += 1;
        }
    }
    encode_pkg_deps_reply(
        &mut rep.payload,
        CMD_QUERY_PKG_DEPS,
        Error::Success,
        &deps[..count],
    );
    let _ = syscall::ipc_send(sender, rep);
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
                reply_to(msg.sender as usize, CMD_SHUTDOWN, Error::CapDenied, 0, 0);
            }
            continue;
        }
        let copy = *msg;
        dispatch(&copy, inbox);
    }
}

fn reserved_system_owner(name: u32) -> Option<u32> {
    const NAME_ASM: u32 = u32::from_le_bytes(*b"asm ");
    match name {
        NAME_PM => Some(PM_PID as u32),
        NAME_MM => Some(MM_PID as u32),
        NAME_REG => Some(IP_PID as u32),
        NAME_STOR => Some(ST_PID as u32),
        NAME_BLK => Some(BLK_PID as u32),
        NAME_VFS => Some(VFS_PID as u32),
        NAME_ASM => Some(ASM_PID as u32),
        NAME_NET => Some(NET_PID as u32),
        _ => None,
    }
}

fn has_system_reg_headroom(regs: &[Entry; REG_CAP], name: u32) -> bool {
    if regs.iter().any(|e| e.used && e.name == name && e.kind == KIND_PROC) {
        return true;
    }
    let free = regs.iter().filter(|e| !e.used).count();
    let sys_present = regs
        .iter()
        .filter(|e| e.used && e.kind == KIND_PROC && reserved_system_owner(e.name).is_some())
        .count();
    free + sys_present > 8
}

fn handle_register(msg: &Message, inbox: &mut Inbox) {
    let sender = msg.sender as usize;
    let name = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap());
    let cmd = msg.payload[0];
    let (owner, kind, realm) = if cmd == CMD_REGISTER_ASM {
        if sender != ASM_PID || reserved_system_owner(name).is_some() {
            reply_to(sender, cmd, Error::CapDenied, 0, 0);
            return;
        }
        let raw_realm = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap());
        let realm = if raw_realm == 0 { REALM_DEFAULT } else { raw_realm };
        if !(REALM_DEFAULT..=MAX_REALM).contains(&realm) {
            reply_to(sender, cmd, Error::InvalidArg, 0, 0);
            return;
        }
        (msg.sender, KIND_ASM_ENTRY, realm)
    } else {
        let req_owner = u32::from_le_bytes(msg.payload[8..12].try_into().unwrap());
        if req_owner == 0
            || (req_owner != msg.sender && sender != PM_PID)
            || reserved_system_owner(name).is_some_and(|sys_pid| req_owner != sys_pid)
        {
            reply_to(sender, cmd, Error::CapDenied, 0, 0);
            return;
        }
        if sender >= SHELL_PID {
            if let Err(err) = inbox.authorize_dynamic_provider_reg(sender) {
                reply_to(sender, cmd, err, 0, 0);
                return;
            }
        }
        (req_owner, KIND_PROC, 0)
    };
    let regs = unsafe { &mut *REGS.0.get() };
    if kind == KIND_PROC && owner >= SHELL_PID as u32 && !has_system_reg_headroom(regs, name) {
        reply_to(sender, cmd, Error::NoFreeSlot, 0, 0);
        return;
    }
    let err = Entry::update_in_realm(regs, name, realm, owner, kind, |e| {
        if kind == KIND_PROC {
            let _ = ensure_proc_handle(e)?;
        }
        Ok(())
    })
    .err()
    .unwrap_or(Error::Success);
    reply_to(sender, cmd, err, 0, 0);
}

fn handle_reg_op(msg: &Message, inbox: &mut Inbox) {
    let sender = msg.sender as usize;
    let Some((name, owner, version, want_reply, count, specs)) = decode_reg_op(&msg.payload) else {
        if msg.payload[3] != 0 {
            reply_to(sender, CMD_REG_OP, Error::InvalidArg, 0, 0);
        }
        return;
    };
    let auth_res = if owner == 0
        || (owner != msg.sender && sender != PM_PID)
        || reserved_system_owner(name).is_some_and(|sys_pid| owner != sys_pid)
    {
        Err(Error::CapDenied)
    } else if sender >= SHELL_PID {
        inbox.authorize_dynamic_provider_reg(sender)
    } else {
        Ok(())
    };
    let regs = unsafe { &mut *REGS.0.get() };
    let result = auth_res.and_then(|()| {
        if owner >= SHELL_PID as u32 && !has_system_reg_headroom(regs, name) {
            return Err(Error::NoFreeSlot);
        }
        Entry::update(regs, name, owner, KIND_PROC, |entry| {
            publish_ops(entry, version, &specs[..count])
        })
    });
    if want_reply {
        reply_to(
            sender,
            CMD_REG_OP,
            result.err().unwrap_or(Error::Success),
            0,
            0,
        );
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

fn handle_query_schema(msg: &Message, inbox: &mut Inbox) {
    let sender = msg.sender as usize;
    if msg.payload[3] == QUERY_CALL {
        let name = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap());
        let mnem = msg.payload[8..12].try_into().unwrap();
        let binding = bind_call(name, mnem, sender, inbox);
        let response = unsafe { &mut *REPLY.0.get() };
        encode_call_reply(&mut response.payload, binding);
        let _ = syscall::ipc_send(sender, response);
        return;
    }
    let svc_idx = msg.payload[1] as usize;
    let op_off = msg.payload[2] as usize;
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
    let sender = msg.sender as usize;
    if sender != PM_PID {
        reply_to(sender, CMD_SET_EXPERIMENTAL, Error::CapDenied, 0, 0);
        return;
    }
    let val = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap());
    if val > 1 {
        reply_to(sender, CMD_SET_EXPERIMENTAL, Error::InvalidArg, 0, 0);
        return;
    }
    unsafe { *ALLOW_EXPERIMENTAL.0.get() = val };
    reply_to(sender, CMD_SET_EXPERIMENTAL, Error::Success, u64::from(val), 0);
}

fn bind_call(
    name: u32,
    mnem: [u8; 4],
    caller: usize,
    inbox: &mut Inbox,
) -> Result<(u32, usize, OpcodeSpec), Error> {
    let (owner, handle, spec) = unsafe {
        let regs = &*REGS.0.get();
        let entry = regs
            .iter()
            .find(|e| e.used && e.name == name && e.schema_ver == SCHEMA_VERSION)
            .ok_or(Error::NotFound)?;
        let spec = *entry.ops[..entry.op_count as usize]
            .iter()
            .find(|s| s.mnem == mnem && s.text_callable())
            .ok_or(Error::NotFound)?;
        let handle = entry.call_handle.ok_or(Error::InvalidPid)?;
        (entry.owner, handle, spec)
    };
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
    if spec.cap_mask != 0 && caller >= SHELL_PID {
        inbox.query_pm_service_cap(caller, u32::from(spec.cap_mask), name.to_le_bytes())?;
    }
    let (err, slot) = syscall::handle_grant(handle, caller, HANDLE_RIGHT_SEND);
    if err != Error::Success {
        // 一个提供者可登记多个名字；同权限的 mint 会返回同一槽号。
        if err == Error::InvalidPid
            && syscall::handle_send(handle, core::ptr::null()) == Error::InvalidPid
        {
            let regs = unsafe { &mut *REGS.0.get() };
            for entry in regs.iter_mut().filter(|e| e.call_handle == Some(handle)) {
                entry.call_handle = None;
            }
        }
        return Err(err);
    }
    Ok((owner, slot, spec))
}

fn handle_dereg_asm(msg: &Message) {
    let sender = msg.sender as usize;
    let name = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap());
    let raw_realm = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap());
    let realm = if raw_realm == 0 { REALM_DEFAULT } else { raw_realm };
    let regs = unsafe { &mut *REGS.0.get() };
    let err = Entry::remove_asm_in_realm(regs, name, realm, msg.sender)
        .err()
        .unwrap_or(Error::Success);
    reply_to(sender, CMD_DEREG_ASM, err, 0, 0);
}

fn handle_dereg_proc(msg: &Message) {
    let sender = msg.sender as usize;
    if sender != PM_PID {
        reply_to(sender, CMD_DEREG_PROC, Error::CapDenied, 0, 0);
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
            // ADR-T3 × F5：`service-assembler` 异常重拉期间仅重置瞬时装配图，
            // 保留已发布的 `ActionView`（`TypedRpc` 与活跃 `Package` 绑定），
            // 随后由重拉的 `service-assembler` 执行 `restore_packages` 校验并按新图剔除失活包动作。
            *entries = [EMPTY_ENTRY; MAX_ENTRIES];
        } else {
            cordis::withdraw_registered(entries, regs, pid as usize);
            let active = cordis::active_selection(entries);
            let actions = &mut *ACTIONS.0.get();
            actions.retain_active_packages(active);
            if pid as usize > sos_services::net_protocol::NET_PID {
                actions.prune_unbound_rpc(|iface| {
                    regs.iter().any(|e| {
                        e.used
                            && e.kind == KIND_PROC
                            && e.name == iface.to_u32_le()
                            && e.schema_ver == SCHEMA_VERSION
                    })
                });
            }
        }
    }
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
    let sender = msg.sender as usize;
    let name = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap());
    let dep = u32::from_le_bytes(msg.payload[8..12].try_into().unwrap());
    let command = msg.payload[0];
    if dep != msg.sender {
        reply_to(sender, command, Error::CapDenied, 0, 0);
        return;
    }
    unsafe {
        let regs = &mut *REGS.0.get();
        for e in regs.iter_mut() {
            if e.used && e.name == name {
                if command == CMD_UNBIND_DEP {
                    e.unbind(dep);
                    reply_to(sender, command, Error::Success, 0, 0);
                } else {
                    reply_to(
                        sender,
                        command,
                        e.bind(dep).err().unwrap_or(Error::Success),
                        0,
                        0,
                    );
                }
                return;
            }
        }
    }
    reply_to(sender, command, Error::NotFound, 0, 0);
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
