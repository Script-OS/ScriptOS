//! `service-pm` —— 进程生命周期、Capability 权限与服务编排中心（固定 PID 1）。
//!
//! 启动顺序（零占位填充进程，按序确定性落位）：
//! - 内核已创建：`0=idle`, `1=service-pm`, `2=service-mm`, `3=service-ipc-reg`
//! - PM 按序启动：`4=service-store` -> `5=service-blk` -> `6=service-vfs`
//!   -> 初始化持久目录 `/data`、`/safe`
//!   -> `7=service-assembler` -> `8=/bin/shell`
//!
//! 稳态占用 6/9 个 2MiB 区块（`store` 3 + `blk` 1 + `vfs` 1 + `shell` 1），
//! 空闲 3 个 2MiB 区块与 7 个进程槽（`9..15`）供 `/bin` 命令、`run <pkg>`、
//! WASM 执行器（`run wasm`）和按需网络渠道（`run net`）使用。

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::cell::UnsafeCell;
use core::panic::PanicInfo;

global_asm!(include_str!("../../entry.S"));

use net::echo::EchoSamples;
use sos_services::asm_protocol::CMD_ACTIVE_PACKAGES;
use sos_services::package_image::{boot_catalog, Carrier, Package};
use sos_services::pm_caps::{AppPackage, ProcessCaps};
use shared::{
    startup, stdin, stdout, Error, Message, DEATH_CAUSE_OFF, DEATH_STATUS_OFF, HANDLE_RIGHT_SEND,
    MAGIC_DEATH, PAGE_PERM_R, PAGE_PERM_RW, WATCH_OP_CLEAR, WATCH_OP_REGISTER,
};
use sos_services::bin_protocol::{
    sealed_bin_app, BIN_APPS, CMD_EXEC, EXEC_GO_MAGIC, IMAGE_CAP, TAG_CAPS, TAG_RUN,
};
use sos_services::blk_protocol::{
    BLK_CACHE_HPA, BLK_PID, BLK_W_VA, BLK_W_VA_PM, CMD_SHUTDOWN as CMD_BLK_SHUTDOWN,
    GO_MAGIC as BLK_GO_MAGIC, NAME_BLK,
};
use sos_services::cap_protocol::{
    CAP_FS_READ, CAP_FS_WRITE, CAP_IPC_USE, CAP_SAFE_ACCESS, CAP_STORE_READ, CAP_TARGET_USER,
    CAP_QUERY_PACKAGE_OFF, CMD_CAP_GRANT, CMD_CAP_QUERY, CMD_CAP_REVOKE, CMD_PKG_SAFE, CMD_SYSTEM_REQUEST,
};
use sos_services::console::{putdec, puthex, putstr};
use sos_services::demo_protocol::CMD_NET_DEMO;
use sos_services::elf::{
    detect_format, BinaryFormat, ElfPlan, PAGE_SIZE as ELF_PAGE_SIZE, PIE_DEFAULT_BASE,
    STACK_BOTTOM_VA, STACK_PAGES, STACK_TOP_VA,
};
use sos_services::exec_protocol::{
    EXEC_CACHE_HPA, EXEC_MODULE_MAX, EXEC_MODULE_OFF, EXEC_W_VA, EXPECTED_INSTRUCTIONS,
    EXPECTED_PRINTS, GO_MAGIC as EXEC_GO_WASM, RESULT_EXEC_ERROR,
    RESULT_MAGIC as EXEC_RESULT_MAGIC, RESULT_OK,
};
use sos_services::mm_protocol::{
    CMD_ALLOC, CMD_ALLOC_PAGE, CMD_FREE, CMD_RECLAIM, CMD_SHUTDOWN as CMD_MM_SHUTDOWN, PERM_RW,
};
use sos_services::net_protocol::{
    CHANNEL_SIMULATED, CMD_METRICS as CMD_NET_METRICS, CMD_RECV as CMD_NET_RECV,
    CMD_SEND as CMD_NET_SEND, CMD_SHUTDOWN as CMD_NET_SHUTDOWN, ERR_NOT_READY,
    ERR_SUCCESS as NET_ERR_SUCCESS, ETHERTYPE_POC, FRAMES_PER_ROUND, FRAME_LEN,
    GO_MAGIC as NET_GO_MAGIC, NAME_NET, NET_CACHE_HPA, NET_DMA_VA, NET_SCRATCH_VA, NET_W_VA,
};
use sos_services::pm_protocol::{IP_PID, MAGIC_WITHDRAW, MAGIC_WITHDRAW_ACK, MM_PID, PM_PID};
use sos_services::protocol::{CMD_CREATE, CMD_EXIT_REQUEST};
use sos_services::reg_protocol::{
    CMD_DEREG_PROC, CMD_LOOKUP, CMD_SHUTDOWN as CMD_REG_SHUTDOWN,
};
use sos_services::shell_protocol::{
    script_offset,
    APP_CRASH, APP_HELLO, APP_NET, APP_PATH, APP_VA_PM, APP_WASM, ARGC_MAX, ARGV_MAX,
    ARGV_OFF, CMD_LAUNCH, CMD_PS, CMD_RUN, CRASH_LEN, ENV_OFF,
    EXEC_FLAG_CAPTURE, HELLO_LEN, LAST_STATUS_FAULT, LAST_STATUS_OFF, PIPE_BUF_OFF, SHELL_PID,
    SHELL_W_VA_PM, STDOUT_OFF, WHICH_CRASH, WHICH_HELLO,
};
use sos_services::store_protocol::{
    ASM_HPA, ASM_PID, CMD_GO, CMD_SHUTDOWN as CMD_ST_SHUTDOWN, IMAGE_VA, MAGIC_GO, MAGIC_GO_F1,
    MAGIC_PREP_READY, MAGIC_STORE_READY, MEGAPAGE, STORE_HPA, ST_PID,
};
use sos_services::syscall;
use sos_services::vfs_protocol::{
    CMD_COMMIT_OVERLAY, CMD_MKDIR, CMD_READ, CMD_RELEASE_PKG_TMP, CMD_SHUTDOWN as CMD_VFS_SHUTDOWN,
    DATA_OFF, ERR_CAP_DENIED, ERR_EXISTS, ERR_NOENT, GO_MAGIC as VFS_GO_MAGIC, NAME_VFS, PATH_OFF,
    READ_FOR_PID_OFF, VFS_CACHE_VA, VFS_IMAGE_LEN, VFS_PID,
};

const PENDING_MAX: usize = 8;
const GRANT_CAP: usize = 16;
const USER_CAPS_BOOT: u32 = CAP_STORE_READ | CAP_IPC_USE;

/// 文件系统长时限授权（rdtime ticks）。
const FS_GRANT_TICKS: u64 = 1_000_000_000;

/// PM 自身地址空间内的瞬时映射窗口（互不重叠，均 2MiB 对齐）。
const VFS_VA_PM: usize = 0x5040_0000;
const EXEC_W_VA_PM: usize = 0x50C0_0000;
const ROOT_INIT_VA_PM: usize = 0x50E0_0000;
const ARGV_SRC_VA_PM: usize = 0x5100_0000;
const NET_W_VA_PM: usize = 0x5120_0000;
const NET_DMA_VA_PM: usize = 0x5140_0000;
/// PM 装载 4KiB W^X 页时的独立单页映射窗口（不与任何 2MiB 大页槽重叠）。
const PAGE_SCRATCH_VA_PM: usize = 0x5200_0000;

/// 按需网络轮次在 shell 块内的帧缓冲偏移（位于空闲高位，不触碰 shell 栈/PATH/DATA/ENV/PIPE）。
const NET_TX_OFF: usize = 0x3_0000;
const NET_RX_OFF: usize = 0x3_4000;
const NET_RECV_RETRY_MAX: usize = 200_000;

#[derive(Clone, Copy)]
struct CapGrant {
    target: u32,
    cap: u32,
    deadline: u64,
}

const EMPTY_GRANT: CapGrant = CapGrant {
    target: 0,
    cap: 0,
    deadline: 0,
};

struct U32Cell(UnsafeCell<u32>);
unsafe impl Sync for U32Cell {}

struct UsizeCell(UnsafeCell<usize>);
unsafe impl Sync for UsizeCell {}

struct Snapshots(UnsafeCell<ProcessCaps>);
unsafe impl Sync for Snapshots {}
static SNAPSHOTS: Snapshots = Snapshots(UnsafeCell::new(ProcessCaps::new()));

struct Grants(UnsafeCell<[CapGrant; GRANT_CAP]>);
unsafe impl Sync for Grants {}
static GRANTS: Grants = Grants(UnsafeCell::new([EMPTY_GRANT; GRANT_CAP]));

static USER_CAPS: U32Cell = U32Cell(UnsafeCell::new(USER_CAPS_BOOT));
static SHUTDOWN_STEP: U32Cell = U32Cell(UnsafeCell::new(0));

static BLK_W_HPA: UsizeCell = UsizeCell(UnsafeCell::new(0));
static VFS_HPA: UsizeCell = UsizeCell(UnsafeCell::new(0));
static SHELL_W_HPA: UsizeCell = UsizeCell(UnsafeCell::new(0));

static J_APP_PID: UsizeCell = UsizeCell(UnsafeCell::new(0));
static J_APP_HPA: UsizeCell = UsizeCell(UnsafeCell::new(0));
static J_APP_NAME: U32Cell = U32Cell(UnsafeCell::new(0));
// 仅包装器启动的 ELF 延后回复。SEND 句柄绑定本代调用者，PID 被复用也不会误投。
const NO_REPLY_SLOT: usize = usize::MAX;
static J_APP_REPLY_SLOT: UsizeCell = UsizeCell(UnsafeCell::new(NO_REPLY_SLOT));

static EXEC_PID_CUR: UsizeCell = UsizeCell(UnsafeCell::new(0));
static EXEC_IMG_HPA: UsizeCell = UsizeCell(UnsafeCell::new(0));
static EXEC_W_HPA: UsizeCell = UsizeCell(UnsafeCell::new(0));
static EXEC_NAME: U32Cell = U32Cell(UnsafeCell::new(0));
static EXEC_FLAGS: U32Cell = U32Cell(UnsafeCell::new(0));
static EXEC_STDIN_LEN: UsizeCell = UsizeCell(UnsafeCell::new(0));

struct MsgCell(UnsafeCell<Message>);
unsafe impl Sync for MsgCell {}
static RECV: MsgCell = MsgCell(UnsafeCell::new(Message::new()));
static REPLY: MsgCell = MsgCell(UnsafeCell::new(Message::new()));

struct PendingQueue(UnsafeCell<[Message; PENDING_MAX]>);
unsafe impl Sync for PendingQueue {}
static PENDING: PendingQueue = PendingQueue(UnsafeCell::new([Message::new(); PENDING_MAX]));
static PENDING_COUNT: UsizeCell = UsizeCell(UnsafeCell::new(0));

#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    cap_snapshot_record(PM_PID);
    cap_snapshot_record(MM_PID);
    cap_snapshot_record(IP_PID);

    boot_services();

    loop {
        let msg = next_msg();
        let sender = msg.sender as usize;

        if msg.payload[0..4] == MAGIC_DEATH.to_le_bytes() {
            handle_death_record(&msg);
            continue;
        }
        // Ignore MM's CMD_SHUTDOWN ack; MM immediately follows with CMD_EXIT_REQUEST.
        if sender == MM_PID && msg.payload[0] == CMD_MM_SHUTDOWN {
            continue;
        }

        match msg.payload[0] {
            CMD_CREATE => handle_create(sender, &msg),
            CMD_EXIT_REQUEST => handle_exit_request(sender, &msg),
            CMD_CAP_QUERY => handle_cap_query(&msg),
            CMD_CAP_GRANT => handle_cap_grant(&msg),
            CMD_CAP_REVOKE => handle_cap_revoke(&msg),
            CMD_PKG_SAFE => handle_pkg_safe(&msg),
            CMD_SYSTEM_REQUEST => handle_system_request(&msg),
            CMD_PS => handle_ps(sender),
            CMD_RUN => handle_run(sender, &msg),
            CMD_EXEC => handle_exec(sender, &msg),
            CMD_NET_DEMO => handle_net_demo(sender),
            other => {
                putstr("[service-pm] unknown command ");
                putdec(other as usize);
                putstr(" from pid ");
                putdec(sender);
                putstr("\n");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 系统服务启动序列（4=store, 5=blk, 6=vfs, 初始化持久目录, 7=assembler, 8=shell）
// ---------------------------------------------------------------------------

fn boot_services() {
    // 1. service-store (PID 4)
    spawn_fixed(STORE_HPA, ST_PID, "service-store");
    // 2. service-blk (PID 5): allocate writable block before process_create
    let blk_w = mm_alloc(BLK_W_VA_PM);
    unsafe { *BLK_W_HPA.0.get() = blk_w };
    spawn_fixed(BLK_CACHE_HPA, BLK_PID, "service-blk");
    assert_ok(
        syscall::map_block(BLK_PID, BLK_W_VA, blk_w, PERM_RW),
        "blk W map",
    );
    {
        let go = unsafe { &mut *REPLY.0.get() };
        *go = Message::new();
        go.payload[0..4].copy_from_slice(&BLK_GO_MAGIC.to_le_bytes());
        go.payload[4..12].copy_from_slice(&(blk_w as u64).to_le_bytes());
        assert_ok(syscall::ipc_send(BLK_PID, go), "blk GO send");
    }
    wait_provider_registered(NAME_BLK);
    assert_ok(
        syscall::map_page(
            ST_PID,
            sos_services::store_protocol::STORE_SECTOR_VA,
            blk_w + sos_services::blk_protocol::STORE_SECTOR_OFF,
            PERM_RW,
        ),
        "store sector page",
    );
    {
        let go = unsafe { &mut *REPLY.0.get() };
        *go = Message::new();
        go.payload[0] = CMD_GO;
        go.payload[4..8].copy_from_slice(&MAGIC_GO.to_le_bytes());
        assert_ok(syscall::ipc_send(ST_PID, go), "store GO send");
    }
    let _ = j_wait_msg(|m| {
        m.sender as usize == ST_PID && m.payload[0..4] == MAGIC_STORE_READY.to_le_bytes()
    });

    // 3. service-vfs (PID 6): materialize flat binary from shared cache into MM pool block
    let vfs_hpa = mm_alloc(VFS_VA_PM);
    unsafe { *VFS_HPA.0.get() = vfs_hpa };
    unsafe {
        for i in 0..VFS_IMAGE_LEN {
            let b = core::ptr::read_volatile((VFS_CACHE_VA + i) as *const u8);
            core::ptr::write_volatile((VFS_VA_PM + i) as *mut u8, b);
        }
    }
    spawn_fixed(vfs_hpa, VFS_PID, "service-vfs");
    {
        let go = unsafe { &mut *REPLY.0.get() };
        *go = Message::new();
        go.payload[0..4].copy_from_slice(&VFS_GO_MAGIC.to_le_bytes());
        go.payload[4..12].copy_from_slice(&(vfs_hpa as u64).to_le_bytes());
        assert_ok(syscall::ipc_send(VFS_PID, go), "vfs GO send");
    }
    wait_provider_registered(NAME_VFS);

    // 4. Mount the workspace root and initialize its persistent directories.
    init_workspace_root();

    // 5. service-assembler (PID 7)
    spawn_fixed(ASM_HPA, ASM_PID, "service-assembler");
    {
        let go = unsafe { &mut *REPLY.0.get() };
        *go = Message::new();
        go.payload[0..4].copy_from_slice(&MAGIC_GO_F1.to_le_bytes());
        assert_ok(syscall::ipc_send(ASM_PID, go), "assembler GO send");
    }
    let _ = j_wait_msg(|m| {
        m.sender as usize == ASM_PID && m.payload[0..4] == MAGIC_PREP_READY.to_le_bytes()
    });

    // 6. Publish PM typed instruction schema & boot /bin/shell (PID 8)
    sos_services::schema::publish_schema(
        sos_services::reg_protocol::NAME_PM,
        PM_PID,
        sos_services::schema::PM_OPS,
    );
    boot_shell();
}

fn spawn_fixed(hpa: usize, expect_pid: usize, name: &str) {
    let (err, pid) = syscall::process_create(hpa, MEGAPAGE, IMAGE_VA);
    if err != Error::Success || pid != expect_pid {
        putstr("[service-pm] PANIC: spawn mismatch for ");
        putstr(name);
        putstr(" (got pid ");
        putdec(pid);
        putstr(", err ");
        putdec(err as usize);
        putstr(")\n");
        loop {}
    }
    cap_snapshot_record(pid);
    assert_ok(syscall::watch(pid, WATCH_OP_REGISTER as usize), "watch");
}

fn wait_provider_registered(name: u32) {
    loop {
        let req = unsafe { &mut *REPLY.0.get() };
        *req = Message::new();
        req.payload[0] = CMD_LOOKUP;
        req.payload[4..8].copy_from_slice(&name.to_le_bytes());
        assert_ok(syscall::ipc_send(IP_PID, req), "lookup send");
        let reply = j_wait_msg(|m| m.sender as usize == IP_PID && m.payload[0] == CMD_LOOKUP);
        if payload_u32(&reply, 4) == 0 {
            return;
        }
        syscall::yield_now();
    }
}

fn init_workspace_root() {
    let deadline = syscall::time() + FS_GRANT_TICKS;
    assert!(
        cap_grant_impl(PM_PID, CAP_FS_READ, deadline)
            && cap_grant_impl(PM_PID, CAP_FS_WRITE, deadline),
        "workspace root access grant failed"
    );
    let hpa = mm_alloc(ROOT_INIT_VA_PM);
    let mut changed = false;
    for dir in ["/data", "/safe"] {
        match fs_req(ROOT_INIT_VA_PM, hpa, CMD_MKDIR, dir, 0).0 {
            0 => changed = true,
            ERR_EXISTS => {}
            err => panic!("cannot initialize {dir}: {err}"),
        }
    }
    if changed {
        assert_eq!(
            fs_req(ROOT_INIT_VA_PM, hpa, CMD_COMMIT_OVERLAY, "/", 0).0,
            0,
            "workspace root commit failed"
        );
    }
    assert!(mm_free(hpa), "workspace root block free failed");
}

fn boot_shell() {
    let shell_w = mm_alloc(SHELL_W_VA_PM);
    unsafe { *SHELL_W_HPA.0.get() = shell_w };

    let (err, len, _) = fs_req(SHELL_W_VA_PM, shell_w, CMD_READ, "/bin/shell", 0);
    assert!(
        err == 0 && len != 0 && len as usize <= IMAGE_CAP,
        "boot_shell READ /bin/shell failed"
    );
    materialize_flat(SHELL_W_VA_PM, len as usize);
    write_argv_block_at(SHELL_W_VA_PM, 0, SHELL_W_VA_PM, 0, 0);

    let (cerr, pid) = syscall::process_create(shell_w, MEGAPAGE, IMAGE_VA);
    if cerr != Error::Success || pid != SHELL_PID {
        panic!("boot_shell process_create mismatch");
    }
    cap_snapshot_record(pid);

    let deadline = syscall::time() + FS_GRANT_TICKS;
    if !cap_grant_impl(pid, CAP_FS_READ, deadline)
        || !cap_grant_impl(pid, CAP_FS_WRITE, deadline)
        || !cap_grant_impl(PM_PID, CAP_FS_READ, deadline)
    {
        panic!("boot_shell FS grant failed");
    }
    assert_ok(syscall::watch(pid, WATCH_OP_REGISTER as usize), "shell watch");
    assert_ok(exec_send_go(pid, shell_w, 0), "shell GO");
}

// ---------------------------------------------------------------------------
// 进程退出协议、死亡失效与有序关机级联
// ---------------------------------------------------------------------------

fn handle_exit_request(sender: usize, msg: &Message) {
    let native = unsafe {
        (sender == *EXEC_PID_CUR.0.get() && *EXEC_NAME.0.get() == APP_PATH)
            || (sender == *J_APP_PID.0.get() && *J_APP_NAME.0.get() == APP_PATH)
    };
    if native {
        // 原生页与存活进程绑定，退出通知到达后才可回收。
        grant_exit(sender);
        return;
    }
    note_exec_status(sender, payload_u32(msg, 4));
    exit_protocol_steps(sender);

    if sender == SHELL_PID {
        cascade_send(CMD_VFS_SHUTDOWN, VFS_PID, 1);
        return;
    }

    let step = unsafe { *SHUTDOWN_STEP.0.get() };
    match (step, sender) {
        (1, VFS_PID) => cascade_send(CMD_ST_SHUTDOWN, ASM_PID, 2),
        (2, ASM_PID) => cascade_send(CMD_ST_SHUTDOWN, ST_PID, 3),
        (3, ST_PID) => cascade_send(CMD_BLK_SHUTDOWN, BLK_PID, 4),
        (4, BLK_PID) => cascade_send(CMD_MM_SHUTDOWN, MM_PID, 5),
        (5, MM_PID) => cascade_send(CMD_REG_SHUTDOWN, IP_PID, 6),
        (6, IP_PID) => syscall::process_exit(),
        _ => {}
    }
}

fn cascade_send(cmd: u8, target: usize, next_step: u32) {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = cmd;
    assert_ok(syscall::ipc_send(target, req), "shutdown cascade send");
    unsafe { *SHUTDOWN_STEP.0.get() = next_step };
}

fn release_process_resources(sender: usize) {
    let (_entry_count, dep_count, deps) = dereg_entries(sender);
    for i in 0..dep_count {
        notify_withdraw(sender, deps[i]);
    }
    let _ = reclaim_blocks(sender);
    cap_scrub_process(sender);
}

fn exit_protocol_steps(sender: usize) {
    release_process_resources(sender);
    let j_app = unsafe { *J_APP_PID.0.get() };
    if sender == j_app && j_app != 0 {
        j_app_freed(0);
    }

    let e_pid = unsafe { *EXEC_PID_CUR.0.get() };
    if sender == e_pid && e_pid != 0 {
        exec_freed();
    }

    if sender == SHELL_PID {
        let w = unsafe { *SHELL_W_HPA.0.get() };
        if w != 0 {
            if !mm_free(w) {
                panic!("shell block free failed");
            }
            unsafe { *SHELL_W_HPA.0.get() = 0 };
        }
    }

    if sender == VFS_PID {
        let w = unsafe { *VFS_HPA.0.get() };
        if w != 0 {
            if !mm_free(w) {
                panic!("vfs block free failed");
            }
            unsafe { *VFS_HPA.0.get() = 0 };
        }
    }

    if sender == BLK_PID {
        let w = unsafe { *BLK_W_HPA.0.get() };
        if w != 0 {
            if !mm_free(w) {
                panic!("blk block free failed");
            }
            unsafe { *BLK_W_HPA.0.get() = 0 };
        }
    }

    if sender == IP_PID {
        let (_ec, dc, ds) = dereg_entries(PM_PID);
        for i in 0..dc {
            notify_withdraw(PM_PID, ds[i]);
        }
        let _ = reclaim_blocks(PM_PID);
    }

    assert_ok(
        syscall::watch(sender, WATCH_OP_CLEAR as usize),
        "watch clear before exit grant",
    );
    grant_exit(sender);
}

fn grant_exit(sender: usize) {
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_EXIT_REQUEST;
    reply.payload[4..8].copy_from_slice(&(Error::Success as u32).to_le_bytes());
    let _ = syscall::ipc_send(sender, reply);
}

fn handle_death_record(msg: &Message) {
    let dying = msg.sender as usize;
    let cause = payload_u32(msg, DEATH_CAUSE_OFF);
    let status = if cause == 0 { payload_u32(msg, DEATH_STATUS_OFF) } else { LAST_STATUS_FAULT };
    let j_app = unsafe { *J_APP_PID.0.get() };
    let j_name = unsafe { *J_APP_NAME.0.get() };
    let e_pid = unsafe { *EXEC_PID_CUR.0.get() };
    let direct_elf = dying == e_pid && unsafe { *EXEC_NAME.0.get() } == APP_PATH;
    // 原生 4KiB ELF/PIE 进程可直接通过 SYSCALL_PROCESS_EXIT(cause=0) 正常退出；
    // 仅在异常故障(cause!=0)或常驻服务意外退出时打印诊断行。
    if cause != 0 || !(direct_elf || (dying == j_app && j_app != 0 && j_name == APP_PATH)) {
        putstr("[service-pm] process ");
        putdec(dying);
        putstr(" terminated unexpectedly (cause=");
        putstr(if cause == 0 { "Exit" } else { "Fault" });
        putstr(") — reclaiming resources\n");
    }

    release_process_resources(dying);

    if dying == j_app && j_app != 0 {
        j_app_freed(status);
    }

    if dying == e_pid && e_pid != 0 {
        publish_last_status(if direct_elf { status } else { LAST_STATUS_FAULT });
        exec_freed();
    }
}

fn notify_withdraw(provider: usize, dep: usize) {
    let notify = unsafe { &mut *REPLY.0.get() };
    *notify = Message::new();
    notify.payload[0..4].copy_from_slice(&MAGIC_WITHDRAW.to_le_bytes());
    notify.payload[4..8].copy_from_slice(&(provider as u32).to_le_bytes());
    if syscall::ipc_send(dep, notify) != Error::Success {
        return;
    }
    let _ = wait_msg(|m| m.payload[0..4] == MAGIC_WITHDRAW_ACK.to_le_bytes());
}

fn dereg_entries(pid: usize) -> (usize, usize, [usize; 4]) {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_DEREG_PROC;
    req.payload[4..12].copy_from_slice(&(pid as u64).to_le_bytes());
    if syscall::ipc_send(IP_PID, req) != Error::Success {
        return (0, 0, [0; 4]);
    }
    let reply = j_wait_msg(|m| m.sender as usize == IP_PID && m.payload[0] == CMD_DEREG_PROC);
    let entry_count = payload_u32(&reply, 8) as usize;
    let dep_count = (payload_u32(&reply, 12) as usize).min(4);
    let mut deps = [0usize; 4];
    for (i, slot) in deps.iter_mut().enumerate() {
        *slot = payload_u32(&reply, 16 + i * 4) as usize;
    }
    (entry_count, dep_count, deps)
}

fn reclaim_blocks(pid: usize) -> usize {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_RECLAIM;
    req.payload[4..12].copy_from_slice(&(pid as u64).to_le_bytes());
    if syscall::ipc_send(MM_PID, req) != Error::Success {
        return 0;
    }
    let reply = wait_msg(|m| m.payload[0] == CMD_RECLAIM);
    payload_u64(&reply, 8) as usize
}

// ---------------------------------------------------------------------------
// Capability 权限管理（启动快照 + 时限授权 + 用户级收窄 + SYSTEM 恒拒）
// ---------------------------------------------------------------------------

fn cap_snapshot_record(pid: usize) {
    cap_scrub_process(pid);
    let user = unsafe { *USER_CAPS.0.get() };
    unsafe { (*SNAPSHOTS.0.get()).slots[pid].caps = user };
}

fn cap_scrub_process(pid: usize) {
    let released = unsafe { (*SNAPSHOTS.0.get()).clear(pid) };
    cap_revoke_impl(pid as u32, u32::MAX);
    if let Some(id) = released {
        let mut req = Message::new();
        req.payload[0] = CMD_RELEASE_PKG_TMP;
        req.payload[4..8].copy_from_slice(&(pid as u32).to_le_bytes());
        req.payload[8..12].copy_from_slice(&id.to_le_bytes());
        assert_ok(syscall::ipc_send(VFS_PID, &req), "package tmp release send");
        let ack = j_wait_msg(|m| m.sender as usize == VFS_PID && m.payload[0] == CMD_RELEASE_PKG_TMP);
        assert_eq!(payload_u32(&ack, 4), 0, "package tmp release failed");
    }
}

/// 清单中的一般权限受父权限及其截止时间约束，包 SAFE 另按当前名称租约裁决。
fn create_app(
    parent: usize, gpa: usize, size: usize, va: usize, package: Option<AppPackage>,
) -> (Error, usize) {
    let file_caps = CAP_FS_READ | CAP_FS_WRITE | CAP_SAFE_ACCESS;
    let inherit = package.map_or(file_caps, |p| p.caps & !CAP_SAFE_ACCESS);
    let caps = [CAP_STORE_READ, CAP_IPC_USE, CAP_FS_READ, CAP_FS_WRITE, CAP_SAFE_ACCESS];
    let leases = caps.map(|cap| {
        if inherit & cap == 0 {
            return None;
        }
        let (err, deadline) = cap_query_impl(parent, cap);
        (err == Error::Success).then_some(deadline)
    });
    let needed = leases
        .iter()
        .flatten()
        .filter(|&&deadline| deadline > 0)
        .count();
    let available = unsafe { (&*GRANTS.0.get()).iter().filter(|g| g.cap == 0).count() };
    if available < needed {
        return (Error::NoFreeSlot, 0);
    }
    let (err, pid) = syscall::process_create(gpa, size, va);
    if err != Error::Success || pid == 0 {
        return (err, pid);
    }
    cap_snapshot_record(pid);
    let snap = unsafe { &mut (*SNAPSHOTS.0.get()).slots[pid] };
    snap.package = package;
    snap.caps &= if package.is_some() { 0 } else { !file_caps };
    for (cap, lease) in caps.into_iter().zip(leases) {
        match lease {
            Some(0) => snap.caps |= cap,
            Some(deadline) => assert!(cap_grant_impl(pid, cap, deadline)),
            None => {}
        }
    }
    (Error::Success, pid)
}

fn cap_query_impl(target: usize, cap: u32) -> (Error, u64) {
    let snapshots = unsafe { &*SNAPSHOTS.0.get() };
    if let Some(snap) = snapshots.slots.get(target) {
        if let Some(package) = snap.package {
            if cap == CAP_SAFE_ACCESS {
                return snapshots.safe_access(package, syscall::time());
            }
        }
        if snap.caps & cap != 0 {
            return (Error::Success, 0);
        }
    }
    let now = syscall::time();
    unsafe {
        let grants = &mut *GRANTS.0.get();
        for g in grants.iter_mut() {
            if g.cap != 0 && g.target as usize == target && (g.cap & cap) != 0 {
                if g.deadline > now {
                    return (Error::Success, g.deadline);
                }
                let expired_at = g.deadline;
                *g = EMPTY_GRANT;
                return (Error::CapExpired, expired_at);
            }
        }
    }
    (Error::CapDenied, 0)
}

fn cap_grant_impl(target: usize, cap: u32, deadline: u64) -> bool {
    unsafe {
        let grants = &mut *GRANTS.0.get();
        for g in grants.iter_mut() {
            if g.cap != 0 && g.target as usize == target && g.cap == cap {
                g.deadline = deadline;
                return true;
            }
        }
        for g in grants.iter_mut() {
            if g.cap == 0 {
                *g = CapGrant {
                    target: target as u32,
                    cap,
                    deadline,
                };
                return true;
            }
        }
    }
    false
}

fn cap_revoke_impl(target: u32, cap: u32) {
    if target == CAP_TARGET_USER {
        let before = unsafe { *USER_CAPS.0.get() };
        unsafe { *USER_CAPS.0.get() = before & !cap };
        return;
    }
    unsafe {
        let grants = &mut *GRANTS.0.get();
        for g in grants.iter_mut() {
            if g.cap != 0 && g.target == target && (g.cap & cap) != 0 {
                *g = EMPTY_GRANT;
            }
        }
    }
}

fn handle_cap_query(msg: &Message) {
    let target = payload_u64(msg, 4) as usize;
    let cap = payload_u32(msg, 12);
    let (err, deadline) = cap_query_impl(target, cap);
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_CAP_QUERY;
    reply.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&deadline.to_le_bytes());
    let id = process_package(target).map_or(0, |p| p.id);
    reply.payload[CAP_QUERY_PACKAGE_OFF..CAP_QUERY_PACKAGE_OFF + 4].copy_from_slice(&id.to_le_bytes());
    let _ = syscall::ipc_send(msg.sender as usize, reply);
}

fn process_package(pid: usize) -> Option<AppPackage> {
    unsafe { (&*SNAPSHOTS.0.get()).slots.get(pid)?.package }
}

fn is_caps_command(pid: usize) -> bool {
    unsafe { pid == *EXEC_PID_CUR.0.get() && *EXEC_NAME.0.get() == TAG_CAPS }
}

fn handle_pkg_safe(msg: &Message) {
    let sender = msg.sender as usize;
    let id = payload_u32(msg, 4);
    let status = if !is_caps_command(sender) {
        Error::CapDenied
    } else if boot_catalog().is_some_and(|catalog| {
        id.checked_sub(1).and_then(|i| catalog.get(i as usize))
            .and_then(|p| catalog.stable_name_id(p.name)) == Some(id)
    }) {
        unsafe { (*SNAPSHOTS.0.get()).set_safe_deadline(id, payload_u64(msg, 8)) };
        Error::Success
    } else {
        Error::NotFound
    };
    let mut reply = Message::new();
    reply.payload[0] = CMD_PKG_SAFE;
    reply.payload[4..8].copy_from_slice(&(status as u32).to_le_bytes());
    let _ = syscall::ipc_send(sender, &reply);
}

fn handle_cap_grant(msg: &Message) {
    let target = payload_u64(msg, 4) as usize;
    let cap = payload_u32(msg, 12);
    let deadline = payload_u64(msg, 16);
    let sender = msg.sender as usize;
    let manages_caps = sender == SHELL_PID || is_caps_command(sender);
    let ok = manages_caps && cap_grant_impl(target, cap, deadline);
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_CAP_GRANT;
    reply.payload[4..8].copy_from_slice(
        &(if ok { Error::Success } else { Error::CapDenied } as u32).to_le_bytes(),
    );
    let _ = syscall::ipc_send(msg.sender as usize, reply);
}

fn handle_cap_revoke(msg: &Message) {
    let target = payload_u64(msg, 4) as u32;
    let cap = payload_u32(msg, 12);
    cap_revoke_impl(target, cap);
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_CAP_REVOKE;
    reply.payload[4..8].copy_from_slice(&(Error::Success as u32).to_le_bytes());
    let _ = syscall::ipc_send(msg.sender as usize, reply);
}

fn handle_system_request(msg: &Message) {
    putstr("[service-pm] SYSTEM request DENIED (boot-only privilege boundary)\n");
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_SYSTEM_REQUEST;
    reply.payload[4..8].copy_from_slice(&(Error::CapDenied as u32).to_le_bytes());
    let _ = syscall::ipc_send(msg.sender as usize, reply);
}

// ---------------------------------------------------------------------------
// `/bin` 命令执行（CMD_EXEC）、`ps`、`run <pkg>`（含 WASM 与按需网络）
// ---------------------------------------------------------------------------

fn handle_create(sender: usize, req: &Message) {
    let size = payload_u32(req, 4) as usize;
    let hpa = payload_u64(req, 8) as usize;
    let va = payload_u64(req, 16) as usize;
    let (err, pid) = if process_package(sender).is_some() {
        (Error::CapDenied, 0)
    } else {
        syscall::process_create(hpa, size, va)
    };
    if err == Error::Success {
        cap_snapshot_record(pid);
        let _ = syscall::watch(pid, WATCH_OP_REGISTER as usize);
    }
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_CREATE;
    reply.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&(pid as u64).to_le_bytes());
    let _ = syscall::ipc_send(sender, reply);
}

fn handle_ps(sender: usize) {
    const BASE_PROCS: &[(usize, &str)] = &[
        (0, "idle"),
        (PM_PID, "service-pm"),
        (MM_PID, "service-mm"),
        (IP_PID, "service-ipc-reg"),
        (ST_PID, "service-store"),
        (BLK_PID, "service-blk"),
        (VFS_PID, "service-vfs"),
        (ASM_PID, "service-assembler"),
        (SHELL_PID, "shell"),
    ];
    let mut count = 0usize;
    for &(pid, name) in BASE_PROCS {
        ps_row(pid, name, "running");
        count += 1;
    }
    let e_pid = unsafe { *EXEC_PID_CUR.0.get() };
    if e_pid != 0 {
        let e_name = unsafe { *EXEC_NAME.0.get() };
        ps_row(e_pid, bin_label(e_name), "running");
        count += 1;
    }
    let j_app = unsafe { *J_APP_PID.0.get() };
    if j_app != 0 {
        let name = unsafe { *J_APP_NAME.0.get() };
        ps_row(j_app, j_app_label(name), "running");
        count += 1;
    }

    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_PS;
    reply.payload[4..8].copy_from_slice(&(Error::Success as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&(count as u64).to_le_bytes());
    let _ = syscall::ipc_send(sender, reply);
}

fn ps_row(pid: usize, name: &str, state: &str) {
    putstr("  pid ");
    putdec(pid);
    putstr("\t");
    putstr(name);
    putstr("\t");
    putstr(state);
    putstr("\n");
}

fn handle_exec(sender: usize, msg: &Message) {
    if sender != SHELL_PID {
        launch_reply(sender, CMD_EXEC, Error::CapDenied, 0);
        return;
    }
    let path_len = payload_u32(msg, 4) as usize;
    let mut path_buf = [0u8; 128];
    let Some(path_bytes) = path_buf.get_mut(..path_len) else {
        launch_reply(sender, CMD_EXEC, Error::InvalidArg, 0);
        return;
    };
    for (i, byte) in path_bytes.iter_mut().enumerate() {
        *byte = vread8(SHELL_W_VA_PM + PATH_OFF + i);
    }
    let Ok(path) = core::str::from_utf8(path_bytes) else {
        launch_reply(sender, CMD_EXEC, Error::InvalidArg, 0);
        return;
    };
    if !path.starts_with('/') {
        launch_reply(sender, CMD_EXEC, Error::InvalidArg, 0);
        return;
    }
    let argv_len = payload_u32(msg, 8) as usize;
    let argv_off = payload_u32(msg, 12) as usize;
    if argv_scan(SHELL_W_VA_PM, argv_off, argv_len).is_none() {
        launch_reply(sender, CMD_EXEC, Error::InvalidArg, 0);
        return;
    }
    let env_len = payload_u32(msg, 16) as usize;
    let env_off = payload_u32(msg, 20) as usize;
    let stdin_len = u16::from_le_bytes(msg.payload[2..4].try_into().unwrap()) as usize;
    if stdin_len > stdin::CAPACITY || env_len > startup::ENV_SIZE || env_off + env_len > MEGAPAGE {
        launch_reply(sender, CMD_EXEC, Error::InvalidArg, 0);
        return;
    }
    // Shell 在等待启动回复期间保持参数和环境不变。
    let argv = unsafe {
        core::slice::from_raw_parts((SHELL_W_VA_PM + argv_off) as *const u8, argv_len)
    };
    let env = unsafe {
        core::slice::from_raw_parts((SHELL_W_VA_PM + env_off) as *const u8, env_len)
    };

    let flags = payload_u32(msg, 24);
    let depth = payload_u32(msg, 28) as usize;
    let context = Startup { argv, env, flags, stdin_len, package: None };
    launch_path(sender, Some(depth), 0, path, context);
}

fn launch_flat(sender: usize, tag: u32, img_hpa: usize, context: Startup<'_>) {
    // 平铺命令的 argv 与启动页使用同一指针基址，环境位于旧镜像的独立偏移。
    context.write_at(APP_VA_PM + ARGV_OFF, APP_VA_PM + ENV_OFF);
    let flags = context.flags;

    let w_hpa = match try_mm_alloc(EXEC_W_VA_PM) {
        Ok(hpa) => hpa,
        Err(err) => {
            let _ = mm_free(img_hpa);
            launch_reply(sender, CMD_EXEC, err, 0);
            return;
        }
    };
    unsafe {
        core::ptr::write_volatile((EXEC_W_VA_PM + STDOUT_OFF) as *mut u32, 0);
        core::ptr::write_volatile((EXEC_W_VA_PM + STDOUT_OFF + 4) as *mut u32, 0);
        if flags & EXEC_FLAG_CAPTURE != 0 {
            core::ptr::write_volatile((EXEC_W_VA_PM + STDOUT_OFF) as *mut u32, 1);
        }
    }

    // 旧的封存工具会续期 Shell 的文件权限；启动包装器必须沿用已有租约。
    let renew = || {
        let deadline = syscall::time() + FS_GRANT_TICKS;
        cap_grant_impl(PM_PID, CAP_FS_READ, deadline)
            && cap_grant_impl(SHELL_PID, CAP_FS_READ, deadline)
            && cap_grant_impl(SHELL_PID, CAP_FS_WRITE, deadline)
    };
    let (cerr, pid) = if tag == TAG_RUN || renew() {
        create_app(sender, img_hpa, MEGAPAGE, IMAGE_VA, None)
    } else {
        (Error::NoFreeSlot, 0)
    };
    if cerr != Error::Success || pid == 0 {
        let _ = mm_free(w_hpa);
        let _ = mm_free(img_hpa);
        let err = if cerr == Error::Success { Error::NoFreeSlot } else { cerr };
        launch_reply(sender, CMD_EXEC, err, 0);
        return;
    }
    assert_ok(
        syscall::map_block(pid, sos_services::bin_protocol::APP_W_VA, w_hpa, PERM_RW),
        "exec W map",
    );
    assert_ok(syscall::watch(pid, WATCH_OP_REGISTER as usize), "exec watch");

    unsafe {
        *EXEC_PID_CUR.0.get() = pid;
        *EXEC_IMG_HPA.0.get() = img_hpa;
        *EXEC_W_HPA.0.get() = w_hpa;
        *EXEC_NAME.0.get() = tag;
        *EXEC_FLAGS.0.get() = flags;
        *EXEC_STDIN_LEN.0.get() = context.stdin_len;
    }
    assert_ok(exec_send_go(pid, w_hpa, flags), "exec GO");

    launch_reply(sender, CMD_EXEC, Error::Success, pid);
}

fn handle_run(sender: usize, msg: &Message) {
    if unsafe { sender != *EXEC_PID_CUR.0.get() || *EXEC_NAME.0.get() != TAG_RUN } {
        launch_reply(sender, CMD_RUN, Error::CapDenied, 0);
        return;
    }
    let name = payload_u32(msg, 4);
    let argv_len = payload_u32(msg, 8) as usize;
    let argv_off = payload_u32(msg, 12) as usize;
    let argv_src = payload_u64(msg, 16) as usize;

    // Special dual-track / on-demand service targets: `run wasm` and `run net`.
    if name == APP_WASM {
        let (flags, stdin_len) = unsafe { (*EXEC_FLAGS.0.get(), *EXEC_STDIN_LEN.0.get()) };
        let result = run_wasm_on_demand(sender, argv_src, flags, stdin_len);
        reply_wasm(sender, CMD_RUN, result);
        return;
    }
    if name == APP_NET {
        let pid = run_net_on_demand(argv_src);
        launch_reply(sender, CMD_RUN, Error::Success, pid);
        return;
    }
    if unsafe { *J_APP_PID.0.get() } != 0 {
        launch_reply(sender, CMD_RUN, Error::NoFreeSlot, 0);
        return;
    }
    if name == APP_PATH {
        run_path_dual_track(sender, argv_src, argv_off, argv_len);
        return;
    }

    let (which, size) = match name {
        APP_HELLO => (WHICH_HELLO, HELLO_LEN),
        APP_CRASH => (WHICH_CRASH, CRASH_LEN),
        _ => {
            launch_reply(sender, CMD_RUN, Error::InvalidArg, 0);
            return;
        }
    };

    let shell_w = unsafe { *SHELL_W_HPA.0.get() };
    let exec_w = unsafe { *EXEC_W_HPA.0.get() };
    let exec_pid = unsafe { *EXEC_PID_CUR.0.get() };
    let (src_va, reuse) = if argv_src != 0 && argv_src == shell_w {
        (SHELL_W_VA_PM, false)
    } else if argv_src != 0 && exec_w != 0 && argv_src == exec_w && exec_pid != 0 {
        (EXEC_W_VA_PM, true)
    } else if argv_src != 0 {
        if syscall::map_block(PM_PID, ARGV_SRC_VA_PM, argv_src, PERM_RW) != Error::Success {
            launch_reply(sender, CMD_RUN, Error::InvalidArg, 0);
            return;
        }
        (ARGV_SRC_VA_PM, false)
    } else {
        launch_reply(sender, CMD_RUN, Error::InvalidArg, 0);
        return;
    };

    let Some(argc) = argv_scan(src_va, argv_off, argv_len) else {
        if src_va == ARGV_SRC_VA_PM {
            let _ = syscall::unmap_block(PM_PID, ARGV_SRC_VA_PM);
        }
        launch_reply(sender, CMD_RUN, Error::InvalidArg, 0);
        return;
    };

    let hpa = if reuse {
        assert_ok(
            syscall::unmap_block(exec_pid, sos_services::bin_protocol::APP_W_VA),
            "run W handoff unmap",
        );
        write_argv_block_at(EXEC_W_VA_PM, argc, EXEC_W_VA_PM, argv_off, argv_len);
        exec_w
    } else {
        let fresh = mm_alloc(APP_VA_PM);
        write_argv_block_at(APP_VA_PM, argc, src_va, argv_off, argv_len);
        if src_va == ARGV_SRC_VA_PM {
            let _ = syscall::unmap_block(PM_PID, ARGV_SRC_VA_PM);
        }
        fresh
    };

    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_LAUNCH;
    req.payload[1] = which;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    req.payload[12..16].copy_from_slice(&(size as u32).to_le_bytes());
    assert_ok(syscall::ipc_send(ASM_PID, req), "launch send");

    let reply = j_wait_msg(|m| m.sender as usize == ASM_PID && m.payload[0] == CMD_LAUNCH);
    let reply_err = payload_u32(&reply, 4);
    let pid = payload_u64(&reply, 8) as usize;
    if reply_err != 0 || pid == 0 {
        panic!("assembler launch failed");
    }

    if reuse {
        unsafe { *EXEC_W_HPA.0.get() = 0 };
    }

    match syscall::watch(pid, WATCH_OP_REGISTER as usize) {
        Error::Success => {
            unsafe {
                *J_APP_PID.0.get() = pid;
                *J_APP_HPA.0.get() = hpa;
                *J_APP_NAME.0.get() = name;
            }
        }
        Error::InvalidPid => {
            // 新启动包在 PM 重新获得时间片前已发生异常并由内核完成死亡转换，立即回收其区块与注册状态。
            putstr("[service-pm] process ");
            putdec(pid);
            putstr(" terminated unexpectedly (cause=Fault) — reclaiming resources\n");
            let _ = dereg_entries(pid);
            let _ = reclaim_blocks(pid);
            if !mm_free(hpa) {
                panic!("launched app block free failed");
            }
        }
        other => assert_ok(other, "app watch"),
    }

    launch_reply(sender, CMD_RUN, Error::Success, pid);
}

fn launch_reply(sender: usize, cmd: u8, err: Error, pid: usize) {
    let _ = syscall::ipc_send(sender, &launch_result(cmd, err, pid, 0));
}

fn launch_result(cmd: u8, err: Error, pid: usize, status: u32) -> Message {
    let mut reply = Message::new();
    reply.payload[0] = cmd;
    reply.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&(pid as u64).to_le_bytes());
    reply.payload[16..20].copy_from_slice(&status.to_le_bytes());
    reply
}

fn reply_wasm(sender: usize, cmd: u8, result: Result<(usize, u32), Error>) {
    match result {
        Ok((pid, status)) => {
            if cmd == CMD_EXEC {
                publish_last_status(status);
            }
            let _ = syscall::ipc_send(sender, &launch_result(cmd, Error::Success, pid, status));
        }
        Err(e) => launch_reply(sender, cmd, e, 0),
    }
}

/// 按需运行 WASM 双轨执行器（`run wasm`）：加载共享缓存区 `service-exec` 与 `wasm-app.wasm`。
fn run_wasm_on_demand(
    parent: usize,
    argv_src: usize,
    flags: u32,
    stdin_len: usize,
) -> Result<(usize, u32), Error> {
    let (exec_w, va) = take_or_alloc_w_block(argv_src, NET_W_VA_PM);
    let context = Startup { argv: &[], env: &[], flags, stdin_len, package: None };
    run_wasm_with_block(parent, exec_w, va, 0, 0, context)
}

fn run_wasm_with_block(
    parent: usize,
    exec_w: usize,
    va: usize,
    custom_len: usize,
    package_id: u32,
    context: Startup<'_>,
) -> Result<(usize, u32), Error> {
    context.write_to(va + startup::WASM_BLOCK_OFF);
    if context.stdin_len > 0 {
        // Shell 等待前台命令完成；WASM 从自己的 W 块读取本次输入。
        unsafe {
            core::ptr::copy_nonoverlapping(
                (SHELL_W_VA_PM + stdin::BLOCK_OFF) as *const u8,
                (va + stdin::BLOCK_OFF) as *mut u8,
                context.stdin_len,
            );
        }
    }
    let capture = context.flags & stdout::CAPTURE != 0;
    let output_va = va + stdout::WASM_BLOCK_OFF;
    if capture {
        vwrite32(output_va, 0);
    }
    let (err, pid) = create_app(parent, EXEC_CACHE_HPA, MEGAPAGE, IMAGE_VA, context.package);
    if err != Error::Success || pid == 0 {
        let _ = mm_free(exec_w);
        return Err(if err == Error::Success {
            Error::NoFreeSlot
        } else {
            err
        });
    }
    assert_ok(
        syscall::map_block(pid, EXEC_W_VA, exec_w, PERM_RW),
        "wasm exec W map",
    );
    assert_ok(syscall::watch(pid, WATCH_OP_REGISTER as usize), "wasm watch");

    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&EXEC_GO_WASM.to_le_bytes());
    go.payload[4..8].copy_from_slice(&(custom_len as u32).to_le_bytes());
    go.payload[8..12].copy_from_slice(&context.flags.to_le_bytes());
    go.payload[12..16].copy_from_slice(&(context.stdin_len as u32).to_le_bytes());
    go.payload[16..20].copy_from_slice(&package_id.to_le_bytes());
    assert_ok(syscall::ipc_send(pid, go), "wasm GO send");

    let res = j_wait_msg(|m| {
        m.sender as usize == pid
            && (payload_u32(m, 0) == EXEC_RESULT_MAGIC || payload_u32(m, 0) == MAGIC_DEATH)
    });
    let end = if payload_u32(&res, 0) == MAGIC_DEATH {
        res
    } else {
        j_wait_msg(|m| {
            m.sender as usize == pid
                && (m.payload[0] == CMD_EXIT_REQUEST || payload_u32(m, 0) == MAGIC_DEATH)
        })
    };
    let status = if payload_u32(&end, 0) == MAGIC_DEATH {
        handle_death_record(&end);
        Ok(LAST_STATUS_FAULT)
    } else {
        // W 块含执行器自己的栈。授予退出后保留 watch，直到内核确认进程死亡。
        grant_exit(pid);
        let death = j_wait_msg(|m| m.sender as usize == pid && payload_u32(m, 0) == MAGIC_DEATH);
        if payload_u32(&death, DEATH_CAUSE_OFF) != 0 {
            handle_death_record(&death);
            Ok(LAST_STATUS_FAULT)
        } else {
            release_process_resources(pid);
            match payload_u32(&res, 4) {
                RESULT_OK if custom_len != 0 || (payload_u64(&res, 8) == EXPECTED_INSTRUCTIONS
                    && payload_u32(&res, 16) == EXPECTED_PRINTS) => Ok(payload_u32(&end, 4)),
                RESULT_OK | RESULT_EXEC_ERROR => Ok(LAST_STATUS_FAULT),
                _ => Err(Error::InvalidArg),
            }
        }
    };
    if status.is_ok() && capture {
        copy_stdout_to_shell(output_va);
    }
    if !mm_free(exec_w) {
        panic!("wasm W block free failed");
    }
    status.map(|code| (pid, code))
}

/// 透明双轨文件执行（`run </vfs/path> [args...]`）：
/// 从 VFS 读取目标载荷，按魔数自动派发至：
/// 1. `\x7fELF`：RISC-V 64 位 ELF / PIE (`ET_EXEC` / `ET_DYN`) 4KiB 细粒度 W^X 装载 + Guard Page 栈；
/// 2. `\0asm`：WebAssembly 模块执行轨（`service-exec`）。
fn run_path_dual_track(sender: usize, argv_src: usize, argv_off: usize, argv_len: usize) {
    // /bin/run 把参数写在自身 W 块。校验并交接同一块，继续使用 MM 已登记的 PM 映射。
    if sender != unsafe { *EXEC_PID_CUR.0.get() }
        || argv_src == 0
        || argv_src != unsafe { *EXEC_W_HPA.0.get() }
        || argv_scan(EXEC_W_VA_PM, argv_off, argv_len).is_none()
    {
        launch_reply(sender, CMD_RUN, Error::InvalidArg, 0);
        return;
    }
    let mut packed = [0u8; ARGV_MAX];
    for (i, byte) in packed[..argv_len].iter_mut().enumerate() {
        *byte = vread8(EXEC_W_VA_PM + argv_off + i);
    }
    let args = &packed[..argv_len];
    let Some(end) = args.iter().position(|&b| b == 0) else {
        launch_reply(sender, CMD_RUN, Error::InvalidArg, 0);
        return;
    };
    let Ok(path) = core::str::from_utf8(&args[..end]) else {
        launch_reply(sender, CMD_RUN, Error::InvalidArg, 0);
        return;
    };
    // 交接的是 W 块；包装器的镜像及其中已初始化的环境仍映射在 APP_VA_PM。
    let env = unsafe {
        core::slice::from_raw_parts((APP_VA_PM + ENV_OFF) as *const u8, startup::ENV_SIZE)
    };
    let flags = unsafe { *EXEC_FLAGS.0.get() };
    let stdin_len = unsafe { *EXEC_STDIN_LEN.0.get() };
    let context = Startup { argv: &args[end + 1..], env, flags, stdin_len, package: None };
    launch_path(sender, None, argv_src, path, context);
}

fn exec_read_error(code: u32) -> Error {
    match code {
        ERR_NOENT => Error::NotFound,
        ERR_CAP_DENIED => Error::CapDenied,
        _ => Error::InvalidArg,
    }
}

fn active_package(sender: usize, name: &str) -> Result<(usize, u32, Package<'static>), Error> {
    let (access, _) = cap_query_impl(sender, CAP_FS_READ);
    if access != Error::Success {
        return Err(access);
    }
    let mut query = Message::new();
    query.payload[0] = CMD_ACTIVE_PACKAGES;
    let err = syscall::ipc_send(IP_PID, &query);
    if err != Error::Success {
        return Err(err);
    }
    let reply = j_wait_msg(|m| m.sender as usize == IP_PID && m.payload[0] == CMD_ACTIVE_PACKAGES);
    let mask = payload_u32(&reply, 8);
    let catalog = boot_catalog().ok_or(Error::NotFound)?;
    let (slot, package) = catalog.find_active(name, mask).ok_or(Error::NotFound)?;
    let id = catalog.stable_name_id(name).ok_or(Error::NotFound)?;
    Ok((slot, id, package))
}

fn launch_path(
    sender: usize,
    script_depth: Option<usize>,
    wrapper_w: usize,
    path: &str,
    mut context: Startup<'_>,
) {
    let cmd = if script_depth.is_some() { CMD_EXEC } else { CMD_RUN };
    let package_wasm = if let Some(name) = path.strip_prefix("/pkg/") {
        let (i, id, package) = match active_package(sender, name) {
            Ok(package) => package,
            Err(err) => {
                launch_reply(sender, cmd, err, 0);
                return;
            }
        };
        context.package = Some(AppPackage { id, caps: package.caps });
        match package.carrier {
            Carrier::Elf => {
                if wrapper_w != 0 {
                    let (hpa, _) = take_or_alloc_w_block(wrapper_w, EXEC_W_VA_PM);
                    assert!(mm_free(hpa), "package wrapper W free failed");
                }
                launch_native(sender, cmd, 0, package.image, context);
                return;
            }
            Carrier::Wasm => Some((i as u32 + 1, package.image.len())),
        }
    } else {
        None
    };
    let (stage, va) = if wrapper_w != 0 {
        take_or_alloc_w_block(wrapper_w, EXEC_W_VA_PM)
    } else {
        match try_mm_alloc(APP_VA_PM) {
            Ok(stage) => (stage, APP_VA_PM),
            Err(err) => {
                launch_reply(sender, cmd, err, 0);
                return;
            }
        }
    };
    if let Some((id, len)) = package_wasm {
        let result = run_wasm_with_block(sender, stage, va, len, id, context);
        reply_wasm(sender, cmd, result);
        return;
    }
    let (err, len, _) = fs_req(va, stage, CMD_READ, path, sender);
    let len = len as usize;
    if err != 0 || len > IMAGE_CAP {
        let _ = mm_free(stage);
        launch_reply(sender, cmd, exec_read_error(err), 0);
        return;
    }
    let file = unsafe { core::slice::from_raw_parts((va + DATA_OFF) as *const u8, len) };
    let format = detect_format(path, file);
    if format == BinaryFormat::Raw && cmd == CMD_EXEC && !file.is_empty() {
        if let Some(entry) = sealed_bin_app(path.as_bytes()) {
            materialize_flat(va, len);
            launch_flat(sender, entry.tag, stage, context);
            return;
        }
    }
    match format {
        BinaryFormat::Wasm if len <= EXEC_MODULE_MAX => {
            // DATA_OFF 与模块缓冲对较大的文件有重叠。
            unsafe { core::ptr::copy(file.as_ptr(), (va + EXEC_MODULE_OFF) as *mut u8, len) };
            let result = run_wasm_with_block(sender, stage, va, len, 0, context);
            reply_wasm(sender, cmd, result);
        }
        BinaryFormat::Elf64 => {
            launch_native(sender, cmd, stage, file, context);
        }
        BinaryFormat::ShellScript if cmd == CMD_EXEC && context.flags & stdout::CAPTURE == 0 => {
            let Some(offset) = script_depth.and_then(script_offset) else {
                let _ = mm_free(stage);
                launch_reply(sender, cmd, Error::NoSpace, 0);
                return;
            };
            // Shell 等待回复期间，当前窗口由 PM 写入同一次 VFS 读取的快照。
            unsafe {
                core::ptr::copy_nonoverlapping(
                    file.as_ptr(), (SHELL_W_VA_PM + offset) as *mut u8, len,
                );
            }
            assert!(mm_free(stage), "script staging block free failed");
            let mut reply = Message::new();
            reply.payload[0] = CMD_EXEC;
            reply.payload[16..20].copy_from_slice(&(len as u32).to_le_bytes());
            let _ = syscall::ipc_send(sender, &reply);
        }
        _ => {
            let _ = mm_free(stage);
            launch_reply(sender, cmd, Error::InvalidArg, 0);
        }
    }
}

// 普通文件的内容来自 MM 临时块，清单 ELF 的内容直接借自共享只读缓存。
fn free_elf_stage(stage: usize) {
    if stage != 0 {
        assert!(mm_free(stage), "elf staging block free failed");
    }
}

fn launch_native(sender: usize, cmd: u8, stage: usize, file: &[u8], context: Startup<'_>) {
    let slot = if cmd == CMD_RUN {
        let (err, slot) = syscall::handle_mint(sender, HANDLE_RIGHT_SEND);
        if err != Error::Success {
            free_elf_stage(stage);
            launch_reply(sender, cmd, err, 0);
            return;
        }
        slot
    } else {
        NO_REPLY_SLOT
    };
    let (err, pid) = launch_elf_4k_wx(sender, stage, file, context);
    if err != Error::Success {
        if slot != NO_REPLY_SLOT {
            let _ = syscall::handle_drop(slot);
        }
        launch_reply(sender, cmd, err, 0);
    } else if cmd == CMD_EXEC {
        unsafe {
            *EXEC_PID_CUR.0.get() = pid;
            *EXEC_NAME.0.get() = APP_PATH;
        }
    } else {
        unsafe {
            *J_APP_PID.0.get() = pid;
            *J_APP_HPA.0.get() = 0;
            *J_APP_NAME.0.get() = APP_PATH;
            *J_APP_REPLY_SLOT.0.get() = slot;
        }
    }
}

fn launch_elf_4k_wx(
    parent: usize,
    exec_w: usize,
    elf_bytes: &[u8],
    context: Startup<'_>,
) -> (Error, usize) {
    let capture = context.flags & stdout::CAPTURE != 0;
    let input = stdin::NATIVE_VA..stdin::NATIVE_VA + context.stdin_len;
    let plan = match ElfPlan::parse(elf_bytes, PIE_DEFAULT_BASE) {
        Ok(p) if !p.pages().iter().any(|page| {
            input.contains(&page.va) || (capture && page.va == stdout::NATIVE_VA)
        }) => p,
        _ => {
            free_elf_stage(exec_w);
            return (Error::InvalidArg, 0);
        }
    };

    let (cerr, pid) = create_app(parent, 0, 0, plan.entry_va, context.package);
    if cerr != Error::Success || pid == 0 {
        free_elf_stage(exec_w);
        return (
            if cerr == Error::Success {
                Error::NoFreeSlot
            } else {
                cerr
            },
            0,
        );
    }

    let mut page_buf = [0u8; ELF_PAGE_SIZE];
    for spec in plan.pages() {
        if plan.fill_page(elf_bytes, spec.va, &mut page_buf).is_err() {
            abort_suspended_elf(pid, exec_w);
            return (Error::InvalidArg, 0);
        }
        let Some(page_gpa) = mm_alloc_page(pid, spec.va, PAGE_SCRATCH_VA_PM) else {
            abort_suspended_elf(pid, exec_w);
            return (Error::NoFreeSlot, 0);
        };
        unsafe {
            core::ptr::copy_nonoverlapping(
                page_buf.as_ptr(),
                PAGE_SCRATCH_VA_PM as *mut u8,
                ELF_PAGE_SIZE,
            );
        }
        let _ = syscall::unmap_page(PM_PID, PAGE_SCRATCH_VA_PM);
        if syscall::map_page(pid, spec.va, page_gpa, spec.perm) != Error::Success {
            abort_suspended_elf(pid, exec_w);
            return (Error::InvalidArg, 0);
        }
    }

    // 分配 4 × 4KiB RW 用户栈（`0x402F_C000..0x4030_0000`），栈底 `0x402F_B000` 保持未映射充当硬件 Guard Page！
    for i in 0..STACK_PAGES {
        let sva = STACK_BOTTOM_VA + i * ELF_PAGE_SIZE;
        let Some(sgpa) = mm_alloc_page(pid, sva, 0) else {
            abort_suspended_elf(pid, exec_w);
            return (Error::NoFreeSlot, 0);
        };
        if syscall::map_page(pid, sva, sgpa, PAGE_PERM_RW) != Error::Success {
            abort_suspended_elf(pid, exec_w);
            return (Error::InvalidArg, 0);
        }
    }

    // 参数表和环境共享一页。MM 清零整页，子进程仅得到只读映射。
    let argv_page_va = startup::NATIVE_VA;
    let Some(argv_gpa) = mm_alloc_page(pid, argv_page_va, PAGE_SCRATCH_VA_PM) else {
        abort_suspended_elf(pid, exec_w);
        return (Error::NoFreeSlot, 0);
    };
    context.write_to(PAGE_SCRATCH_VA_PM);
    vwrite32(PAGE_SCRATCH_VA_PM + stdout::STARTUP_FLAGS_OFF, context.flags);
    vwrite32(PAGE_SCRATCH_VA_PM + stdin::STARTUP_LEN_OFF, context.stdin_len as u32);
    let _ = syscall::unmap_page(PM_PID, PAGE_SCRATCH_VA_PM);
    if syscall::map_page(pid, argv_page_va, argv_gpa, PAGE_PERM_R) != Error::Success {
        abort_suspended_elf(pid, exec_w);
        return (Error::InvalidArg, 0);
    }
    let err = map_elf_stdio(pid, context.stdin_len, capture);
    if err != Error::Success {
        abort_suspended_elf(pid, exec_w);
        return (err, 0);
    }

    // 装载完成后立即释放 2MiB 临时读取块，仅保留细粒度 4KiB 页运行！
    free_elf_stage(exec_w);

    assert_ok(syscall::watch(pid, WATCH_OP_REGISTER as usize), "elf watch");

    let serr = syscall::process_start(pid, plan.entry_va, STACK_TOP_VA);
    if serr != Error::Success {
        panic!("elf process_start failed");
    }
    (Error::Success, pid)
}

fn map_elf_stdio(pid: usize, stdin_len: usize, capture: bool) -> Error {
    let shell = unsafe { *SHELL_W_HPA.0.get() };
    // 输入与启动页共享 L0。Shell 已将最后一页的无效尾部清零。
    let input_pages = (0..stdin_len).step_by(ELF_PAGE_SIZE).map(|off| {
        (stdin::NATIVE_VA + off, shell + stdin::BLOCK_OFF + off, PAGE_PERM_R)
    });
    let output = capture.then(|| {
        // 输出页可读写，借出前清零整页。
        unsafe {
            core::ptr::write_bytes((SHELL_W_VA_PM + PIPE_BUF_OFF) as *mut u8, 0, ELF_PAGE_SIZE);
        }
        (stdout::NATIVE_VA, shell + PIPE_BUF_OFF, PAGE_PERM_RW)
    });
    let pages = input_pages.chain(output);
    for (i, (va, gpa, perm)) in pages.clone().enumerate() {
        let err = syscall::map_page(pid, va, gpa, perm);
        if err != Error::Success {
            // 借页归 Shell，MM 不会在子进程的回收中撤掉这些映射。
            for (mapped, _, _) in pages.take(i) {
                let _ = syscall::unmap_page(pid, mapped);
            }
            return err;
        }
    }
    Error::Success
}

fn abort_suspended_elf(pid: usize, exec_w: usize) {
    cap_scrub_process(pid);
    let _ = syscall::unmap_page(PM_PID, PAGE_SCRATCH_VA_PM);
    let _ = reclaim_blocks(pid);
    free_elf_stage(exec_w);
}

fn mm_alloc_page(target_pid: usize, target_va: usize, caller_va: usize) -> Option<usize> {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_ALLOC_PAGE;
    req.payload[4..8].copy_from_slice(&(target_pid as u32).to_le_bytes());
    req.payload[8..16].copy_from_slice(&(target_va as u64).to_le_bytes());
    req.payload[16..24].copy_from_slice(&(caller_va as u64).to_le_bytes());
    if syscall::ipc_send(MM_PID, req) != Error::Success {
        return None;
    }
    let reply = j_wait_msg(|m| m.sender as usize == MM_PID && m.payload[0] == CMD_ALLOC_PAGE);
    if payload_u32(&reply, 4) != 0 {
        return None;
    }
    let gpa = payload_u64(&reply, 16) as usize;
    if gpa == 0 {
        None
    } else {
        Some(gpa)
    }
}

struct Startup<'a> {
    argv: &'a [u8],
    env: &'a [u8],
    flags: u32,
    stdin_len: usize,
    package: Option<AppPackage>,
}

impl Startup<'_> {
    fn write_to(&self, dst_va: usize) {
        self.write_at(dst_va, dst_va + startup::ARGV_SIZE);
    }

    /// argv_scan 已验证参数表、字符串和各自的 NUL 合计不超过 ARGV_SIZE。
    fn write_at(&self, argv_va: usize, env_va: usize) {
        let dst = unsafe { core::slice::from_raw_parts_mut(argv_va as *mut u8, startup::ARGV_SIZE) };
        dst.fill(0);
        let args = self.argv.split(|&b| b == 0).filter(|arg| !arg.is_empty());
        let argc = args.clone().count();
        dst[..4].copy_from_slice(&(argc as u32).to_le_bytes());
        let mut pos = 4 + 4 * argc;
        for (i, arg) in args.enumerate() {
            let ptr = (startup::NATIVE_VA + pos) as u32;
            dst[4 + i * 4..8 + i * 4].copy_from_slice(&ptr.to_le_bytes());
            dst[pos..pos + arg.len()].copy_from_slice(arg);
            pos += arg.len() + 1;
        }
        let env = unsafe { core::slice::from_raw_parts_mut(env_va as *mut u8, startup::ENV_SIZE) };
        env[..self.env.len()].copy_from_slice(self.env);
        env[self.env.len()..].fill(0);
    }
}

/// 按需运行网络渠道服务并完成一轮指标实测（`run net` / `CMD_NET_DEMO`）。
fn run_net_on_demand(argv_src: usize) -> usize {
    let (net_w, _) = take_or_alloc_w_block(argv_src, NET_W_VA_PM);
    let net_dma = mm_alloc(NET_DMA_VA_PM);
    let shell_w = unsafe { *SHELL_W_HPA.0.get() };
    if shell_w == 0 {
        panic!("shell W HPA missing for net scratch");
    }

    let (err, pid) = syscall::process_create(NET_CACHE_HPA, MEGAPAGE, IMAGE_VA);
    if err != Error::Success || pid == 0 {
        panic!("service-net process_create failed");
    }
    let m1 = syscall::map_block(pid, NET_W_VA, net_w, PERM_RW);
    let m2 = syscall::map_block(pid, NET_DMA_VA, net_dma, PERM_RW);
    let m3 = syscall::map_block(pid, NET_SCRATCH_VA, shell_w, PERM_RW);
    if m1 != Error::Success || m2 != Error::Success || m3 != Error::Success {
        panic!("service-net block mapping failed");
    }
    cap_snapshot_record(pid);
    assert_ok(syscall::watch(pid, WATCH_OP_REGISTER as usize), "net watch");

    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&NET_GO_MAGIC.to_le_bytes());
    go.payload[4..8].copy_from_slice(&CHANNEL_SIMULATED.to_le_bytes());
    go.payload[8..16].copy_from_slice(&(net_dma as u64).to_le_bytes());
    assert_ok(syscall::ipc_send(pid, go), "net GO send");
    wait_provider_registered(NAME_NET);

    let (ok, rx_bytes, tp, rx_frames) = demo_net_round(pid);
    if !ok {
        panic!("net simulated channel round failed");
    }
    putstr("net: channel=simulated frames=");
    putdec(rx_frames as usize);
    putstr(" rx_bytes=");
    putdec(rx_bytes as usize);
    putstr(" throughput=");
    putdec(tp as usize);
    putstr(" bps\n");

    let sd = unsafe { &mut *REPLY.0.get() };
    *sd = Message::new();
    sd.payload[0] = CMD_NET_SHUTDOWN;
    assert_ok(syscall::ipc_send(pid, sd), "net shutdown send");

    let _ = j_wait_msg(|m| m.sender as usize == pid && m.payload[0] == CMD_EXIT_REQUEST);
    exit_protocol_steps(pid);
    if !mm_free(net_w) || !mm_free(net_dma) {
        panic!("net block free failed");
    }
    pid
}

fn handle_net_demo(sender: usize) {
    let net_w = mm_alloc(NET_W_VA_PM);
    let net_dma = mm_alloc(NET_DMA_VA_PM);
    let shell_w = unsafe { *SHELL_W_HPA.0.get() };
    let (err, pid) = syscall::process_create(NET_CACHE_HPA, MEGAPAGE, IMAGE_VA);
    if err != Error::Success || pid == 0 {
        panic!("net demo process_create failed");
    }
    assert_ok(syscall::map_block(pid, NET_W_VA, net_w, PERM_RW), "net W");
    assert_ok(syscall::map_block(pid, NET_DMA_VA, net_dma, PERM_RW), "net DMA");
    assert_ok(syscall::map_block(pid, NET_SCRATCH_VA, shell_w, PERM_RW), "net scratch");
    cap_snapshot_record(pid);
    assert_ok(syscall::watch(pid, WATCH_OP_REGISTER as usize), "net watch");

    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&NET_GO_MAGIC.to_le_bytes());
    go.payload[4..8].copy_from_slice(&CHANNEL_SIMULATED.to_le_bytes());
    go.payload[8..16].copy_from_slice(&(net_dma as u64).to_le_bytes());
    assert_ok(syscall::ipc_send(pid, go), "net GO");
    wait_provider_registered(NAME_NET);

    let (ok, rx_bytes, tp, _) = demo_net_round(pid);
    if !ok {
        panic!("net demo round failed");
    }
    let sd = unsafe { &mut *REPLY.0.get() };
    *sd = Message::new();
    sd.payload[0] = CMD_NET_SHUTDOWN;
    assert_ok(syscall::ipc_send(pid, sd), "net shutdown");
    let _ = j_wait_msg(|m| m.sender as usize == pid && m.payload[0] == CMD_EXIT_REQUEST);
    exit_protocol_steps(pid);
    let _ = mm_free(net_w);
    let _ = mm_free(net_dma);

    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_NET_DEMO;
    reply.payload[4..8].copy_from_slice(&(Error::Success as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&rx_bytes.to_le_bytes());
    reply.payload[16..24].copy_from_slice(&tp.to_le_bytes());
    let _ = syscall::ipc_send(sender, reply);
}

fn take_or_alloc_w_block(argv_src: usize, fallback_va: usize) -> (usize, usize) {
    let exec_w = unsafe { *EXEC_W_HPA.0.get() };
    let exec_pid = unsafe { *EXEC_PID_CUR.0.get() };
    if argv_src != 0 && exec_w != 0 && argv_src == exec_w && exec_pid != 0 {
        assert_ok(
            syscall::unmap_block(exec_pid, sos_services::bin_protocol::APP_W_VA),
            "handoff unmap",
        );
        unsafe { *EXEC_W_HPA.0.get() = 0 };
        (exec_w, EXEC_W_VA_PM)
    } else {
        (mm_alloc(fallback_va), fallback_va)
    }
}

fn demo_net_round(net_pid: usize) -> (bool, u64, u64, u32) {
    const DST_MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
    const SRC_MAC: [u8; 6] = [0x02, 0x00, 0x00, 0x00, 0x00, 0x01];

    for j in 0..FRAMES_PER_ROUND {
        let base = SHELL_W_VA_PM + NET_TX_OFF + j * FRAME_LEN;
        unsafe {
            for (i, b) in DST_MAC.iter().enumerate() {
                core::ptr::write_volatile((base + i) as *mut u8, *b);
            }
            for (i, b) in SRC_MAC.iter().enumerate() {
                core::ptr::write_volatile((base + 6 + i) as *mut u8, *b);
            }
            core::ptr::write_volatile((base + 12) as *mut u8, (ETHERTYPE_POC & 0xFF) as u8);
            core::ptr::write_volatile((base + 13) as *mut u8, (ETHERTYPE_POC >> 8) as u8);
            for i in 0..FRAME_LEN - 14 {
                let v = (j as u8)
                    .wrapping_mul(67)
                    .wrapping_add((i as u8).wrapping_mul(13))
                    .wrapping_add(0x42);
                core::ptr::write_volatile((base + 14 + i) as *mut u8, v);
            }
        }
    }
    for i in 0..FRAMES_PER_ROUND * FRAME_LEN {
        unsafe { core::ptr::write_volatile((SHELL_W_VA_PM + NET_RX_OFF + i) as *mut u8, 0) };
    }
    let expected: [&[u8]; FRAMES_PER_ROUND] = core::array::from_fn(|i| unsafe {
        core::slice::from_raw_parts(
            (SHELL_W_VA_PM + NET_TX_OFF + i * FRAME_LEN) as *const u8,
            FRAME_LEN,
        )
    });
    let mut samples = EchoSamples::<FRAMES_PER_ROUND>::new();

    for j in 0..FRAMES_PER_ROUND {
        samples.sent(j, syscall::time());
        let req = unsafe { &mut *REPLY.0.get() };
        *req = Message::new();
        req.payload[0] = CMD_NET_SEND;
        req.payload[12..16].copy_from_slice(&((NET_TX_OFF + j * FRAME_LEN) as u32).to_le_bytes());
        req.payload[16..20].copy_from_slice(&(FRAME_LEN as u32).to_le_bytes());
        if syscall::ipc_send(net_pid, req) != Error::Success {
            return (false, 0, 0, 0);
        }
        let reply = j_wait_msg(|m| m.sender as usize == net_pid && m.payload[0] == CMD_NET_SEND);
        if payload_u32(&reply, 4) != NET_ERR_SUCCESS {
            return (false, 0, 0, 0);
        }
    }

    for j in 0..FRAMES_PER_ROUND {
        let mut retries = 0usize;
        loop {
            let req = unsafe { &mut *REPLY.0.get() };
            *req = Message::new();
            req.payload[0] = CMD_NET_RECV;
            req.payload[12..16]
                .copy_from_slice(&((NET_RX_OFF + j * FRAME_LEN) as u32).to_le_bytes());
            req.payload[16..20].copy_from_slice(&(FRAME_LEN as u32).to_le_bytes());
            if syscall::ipc_send(net_pid, req) != Error::Success {
                return (false, 0, 0, 0);
            }
            let reply =
                j_wait_msg(|m| m.sender as usize == net_pid && m.payload[0] == CMD_NET_RECV);
            let code = payload_u32(&reply, 4);
            if code == NET_ERR_SUCCESS {
                if payload_u64(&reply, 8) as usize != FRAME_LEN {
                    return (false, 0, 0, 0);
                }
                let mut frame = [0u8; FRAME_LEN];
                for (off, byte) in frame.iter_mut().enumerate() {
                    *byte = unsafe {
                        core::ptr::read_volatile(
                            (SHELL_W_VA_PM + NET_RX_OFF + j * FRAME_LEN + off) as *const u8,
                        )
                    };
                }
                if samples.received(&frame, &expected, syscall::time()).is_none() {
                    return (false, 0, 0, 0);
                }
                break;
            }
            if code != ERR_NOT_READY {
                return (false, 0, 0, 0);
            }
            retries += 1;
            if retries >= NET_RECV_RETRY_MAX {
                return (false, 0, 0, 0);
            }
            syscall::yield_now();
        }
    }

    if samples.count() != FRAMES_PER_ROUND {
        return (false, 0, 0, 0);
    }
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_NET_METRICS;
    if syscall::ipc_send(net_pid, req) != Error::Success {
        return (false, 0, 0, 0);
    }
    let reply = j_wait_msg(|m| m.sender as usize == net_pid && m.payload[0] == CMD_NET_METRICS);
    let tp = payload_u64(&reply, 8);
    let rx_frames = payload_u32(&reply, 24);
    if rx_frames as usize != FRAMES_PER_ROUND {
        return (false, 0, 0, 0);
    }
    (true, rx_frames as u64 * FRAME_LEN as u64, tp, rx_frames)
}

// ---------------------------------------------------------------------------
// VFS / MM / Argv / 消息队列辅助函数
// ---------------------------------------------------------------------------

fn materialize_flat(va: usize, len: usize) {
    unsafe { core::ptr::copy((va + DATA_OFF) as *const u8, va as *mut u8, len) };
}

fn fs_req(
    client_va: usize,
    client_hpa: usize,
    cmd: u8,
    path: &str,
    requester: usize,
) -> (u32, u64, u64) {
    unsafe {
        for (i, b) in path.as_bytes().iter().enumerate() {
            core::ptr::write_volatile((client_va + PATH_OFF + i) as *mut u8, *b);
        }
        core::ptr::write_volatile((client_va + PATH_OFF + path.len()) as *mut u8, 0);
    }
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = cmd;
    req.payload[READ_FOR_PID_OFF] = requester as u8;
    req.payload[4..12].copy_from_slice(&(client_hpa as u64).to_le_bytes());
    req.payload[12..16].copy_from_slice(&(PATH_OFF as u32).to_le_bytes());
    req.payload[16..20].copy_from_slice(&(path.len() as u32).to_le_bytes());
    req.payload[20..24].copy_from_slice(&(DATA_OFF as u32).to_le_bytes());
    assert_ok(syscall::ipc_send(VFS_PID, req), "vfs request send");
    let reply = j_wait_msg(|m| m.sender as usize == VFS_PID && m.payload[0] == cmd);
    (
        payload_u32(&reply, 4),
        payload_u64(&reply, 8),
        payload_u64(&reply, 16),
    )
}

fn exec_send_go(pid: usize, w_hpa: usize, flags: u32) -> Error {
    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&EXEC_GO_MAGIC.to_le_bytes());
    go.payload[4..12].copy_from_slice(&(w_hpa as u64).to_le_bytes());
    go.payload[12..16].copy_from_slice(&flags.to_le_bytes());
    syscall::ipc_send(pid, go)
}

fn note_exec_status(sender: usize, code: u32) {
    let e_pid = unsafe { *EXEC_PID_CUR.0.get() };
    if e_pid != 0 && sender == e_pid {
        publish_last_status(code);
    }
}

fn publish_last_status(code: u32) {
    let sw = unsafe { *SHELL_W_HPA.0.get() };
    if sw != 0 {
        unsafe {
            core::ptr::write_volatile((SHELL_W_VA_PM + LAST_STATUS_OFF) as *mut u32, code);
        }
    }
}

fn copy_stdout_to_shell(src: usize) {
    let sw = unsafe { *SHELL_W_HPA.0.get() };
    if sw == 0 {
        return;
    }
    // 生产者已停止写入。src 指向 WASM 的输出区，或平铺命令 flag 字段之后的输出区。
    let input = unsafe { &*(src as *const stdout::Output) };
    let output = unsafe { &mut *((SHELL_W_VA_PM + PIPE_BUF_OFF) as *mut stdout::Output) };
    let n = (input.len as usize).min(stdout::CAPACITY);
    output.bytes[..n].copy_from_slice(&input.bytes[..n]);
    output.len = n as u32;
}

fn exec_freed() {
    let pid = unsafe { *EXEC_PID_CUR.0.get() };
    let direct_elf = unsafe { *EXEC_NAME.0.get() } == APP_PATH;
    let img = unsafe { *EXEC_IMG_HPA.0.get() };
    let w = unsafe { *EXEC_W_HPA.0.get() };
    let flags = unsafe { *EXEC_FLAGS.0.get() };
    if (flags & EXEC_FLAG_CAPTURE) != 0 && w != 0 {
        copy_stdout_to_shell(EXEC_W_VA_PM + STDOUT_OFF + 4);
    }
    if !direct_elf && !mm_free(img) {
        panic!("exec image block free failed");
    }
    if w != 0 && !mm_free(w) {
        panic!("exec W block free failed");
    }
    unsafe {
        *EXEC_PID_CUR.0.get() = 0;
        *EXEC_IMG_HPA.0.get() = 0;
        *EXEC_W_HPA.0.get() = 0;
        *EXEC_NAME.0.get() = 0;
        *EXEC_FLAGS.0.get() = 0;
        *EXEC_STDIN_LEN.0.get() = 0;
    }
    if direct_elf {
        launch_reply(SHELL_PID, CMD_EXEC, Error::Success, pid);
    }
}

fn j_app_freed(status: u32) {
    let pid = unsafe { *J_APP_PID.0.get() };
    let hpa = unsafe { *J_APP_HPA.0.get() };
    if hpa != 0 && !mm_free(hpa) {
        panic!("launched app block free failed");
    }
    let slot = unsafe {
        *J_APP_PID.0.get() = 0;
        *J_APP_HPA.0.get() = 0;
        *J_APP_NAME.0.get() = 0;
        core::mem::replace(&mut *J_APP_REPLY_SLOT.0.get(), NO_REPLY_SLOT)
    };
    if slot != NO_REPLY_SLOT {
        let reply = launch_result(CMD_RUN, Error::Success, pid, status);
        let _ = syscall::handle_send(slot, &reply);
        let _ = syscall::handle_drop(slot);
    }
}

fn mm_alloc(va: usize) -> usize {
    try_mm_alloc(va).unwrap_or_else(|err| {
        putstr("[service-pm] PANIC: mm_alloc failed for VA ");
        puthex(va);
        putstr(" err=");
        putdec(err as usize);
        putstr("\n");
        loop {}
    })
}

fn try_mm_alloc(va: usize) -> Result<usize, Error> {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_ALLOC;
    req.payload[8..16].copy_from_slice(&(va as u64).to_le_bytes());
    let err = syscall::ipc_send(MM_PID, req);
    if err != Error::Success {
        return Err(err);
    }
    let reply = j_wait_msg(|m| m.sender as usize == MM_PID && m.payload[0] == CMD_ALLOC);
    let err = syscall::err_of(payload_u32(&reply, 4) as usize);
    if err != Error::Success {
        return Err(err);
    }
    let hpa = payload_u64(&reply, 16) as usize;
    if hpa == 0 {
        return Err(Error::InvalidArg);
    }
    Ok(hpa)
}

fn mm_free(hpa: usize) -> bool {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_FREE;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    assert_ok(syscall::ipc_send(MM_PID, req), "mm_free send");
    let reply = j_wait_msg(|m| m.sender as usize == MM_PID && m.payload[0] == CMD_FREE);
    payload_u32(&reply, 4) == 0
}

fn bin_label(tag: u32) -> &'static str {
    if tag == APP_PATH {
        return "elf";
    }
    BIN_APPS
        .iter()
        .find(|a| a.tag == tag)
        .map(|a| a.name)
        .unwrap_or("?")
}

fn j_app_label(name: u32) -> &'static str {
    match name {
        APP_HELLO => "hello",
        APP_CRASH => "crash",
        _ => "?",
    }
}

#[inline]
fn vread8(va: usize) -> u8 {
    unsafe { core::ptr::read_volatile(va as *const u8) }
}

#[inline]
fn vwrite8(va: usize, b: u8) {
    unsafe { core::ptr::write_volatile(va as *mut u8, b) }
}

#[inline]
fn vwrite32(va: usize, v: u32) {
    unsafe { core::ptr::write_volatile(va as *mut u32, v) }
}

fn argv_scan(src_va: usize, off: usize, len: usize) -> Option<usize> {
    if len == 0 {
        return Some(0);
    }
    if off.checked_add(len).map_or(true, |e| e > MEGAPAGE) {
        return None;
    }
    let mut argc = 0usize;
    let mut cur = 0usize;
    while cur < len {
        while cur < len && vread8(src_va + off + cur) == 0 {
            cur += 1;
        }
        if cur >= len {
            break;
        }
        argc += 1;
        if argc > ARGC_MAX {
            return None;
        }
        while cur < len && vread8(src_va + off + cur) != 0 {
            cur += 1;
        }
        if cur == len {
            return None;
        }
    }
    let total = 4usize
        .checked_add(4usize.checked_mul(argc)?)?
        .checked_add(len)?;
    if total > ARGV_MAX {
        return None;
    }
    Some(argc)
}

fn write_argv_block_at(dst_base: usize, argc: usize, src_va: usize, off: usize, len: usize) {
    let base = dst_base + ARGV_OFF;
    vwrite32(base, argc as u32);
    if argc == 0 {
        return;
    }
    let header_len = 4 + 4 * argc;
    let mut cur = 0usize;
    let mut idx = 0usize;
    let mut cum = 0usize;
    while cur < len {
        while cur < len && vread8(src_va + off + cur) == 0 {
            cur += 1;
        }
        if cur >= len {
            break;
        }
        let ptr = IMAGE_VA + ARGV_OFF + header_len + cum;
        vwrite32(base + 4 + 4 * idx, ptr as u32);
        let start = cur;
        while cur < len && vread8(src_va + off + cur) != 0 {
            cur += 1;
        }
        for k in 0..=(cur - start) {
            let b = if k == cur - start {
                0
            } else {
                vread8(src_va + off + start + k)
            };
            vwrite8(base + header_len + cum + k, b);
        }
        cum += cur - start + 1;
        idx += 1;
    }
}

fn payload_u32(msg: &Message, off: usize) -> u32 {
    unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(off) as *const u32) }
}

fn payload_u64(msg: &Message, off: usize) -> u64 {
    (payload_u32(msg, off) as u64) | ((payload_u32(msg, off + 4) as u64) << 32)
}

fn next_msg() -> Message {
    match pop_pending() {
        Some(m) => m,
        None => recv_msg(),
    }
}

fn recv_msg() -> Message {
    let msg = unsafe { &mut *RECV.0.get() };
    let _ = syscall::ipc_recv(msg);
    *msg
}

fn wait_msg<F: Fn(&Message) -> bool>(pred: F) -> Message {
    loop {
        if let Some(m) = pop_pending() {
            if pred(&m) {
                return m;
            }
            if !push_pending_front(&m) {
                panic!("pending queue overflow");
            }
        }
        let msg = recv_msg();
        if pred(&msg) {
            return msg;
        }
        if !stash(&msg) {
            panic!("pending queue overflow");
        }
    }
}

fn j_wait_msg<F: Fn(&Message) -> bool>(pred: F) -> Message {
    loop {
        if let Some(m) = pop_pending() {
            if pred(&m) {
                return m;
            }
            if m.payload[0] == CMD_CAP_QUERY {
                handle_cap_query(&m);
                continue;
            }
            if !push_pending_front(&m) {
                panic!("pending queue overflow");
            }
        }
        let msg = recv_msg();
        if pred(&msg) {
            return msg;
        }
        if msg.payload[0] == CMD_CAP_QUERY {
            handle_cap_query(&msg);
            continue;
        }
        if !stash(&msg) {
            panic!("pending queue overflow");
        }
    }
}

fn stash(msg: &Message) -> bool {
    unsafe {
        let count = *PENDING_COUNT.0.get();
        if count >= PENDING_MAX {
            return false;
        }
        (&mut *PENDING.0.get())[count] = *msg;
        *PENDING_COUNT.0.get() = count + 1;
    }
    true
}

fn pop_pending() -> Option<Message> {
    unsafe {
        let count = *PENDING_COUNT.0.get();
        if count == 0 {
            return None;
        }
        let msg = (&*PENDING.0.get())[0];
        let pending = &mut *PENDING.0.get();
        for i in 0..count - 1 {
            pending[i] = pending[i + 1];
        }
        *PENDING_COUNT.0.get() = count - 1;
        Some(msg)
    }
}

fn push_pending_front(msg: &Message) -> bool {
    unsafe {
        let count = *PENDING_COUNT.0.get();
        if count >= PENDING_MAX {
            return false;
        }
        let pending = &mut *PENDING.0.get();
        for i in (0..count).rev() {
            pending[i + 1] = pending[i];
        }
        pending[0] = *msg;
        *PENDING_COUNT.0.get() = count + 1;
    }
    true
}

fn assert_ok(err: Error, label: &str) {
    if err != Error::Success {
        putstr("[service-pm] PANIC: ");
        putstr(label);
        putstr(" err=");
        putdec(err as usize);
        putstr("\n");
        loop {}
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[service-pm] PANIC: ");
    if let Some(loc) = info.location() {
        putstr(loc.file());
        putstr(":");
        putdec(loc.line() as usize);
    }
    putstr("\n");
    loop {}
}
