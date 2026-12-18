//! `service-pm` —— 进程生命周期、Capability 权限、4 KiB W^X PIE 装载与 F5 服务监督树中心（固定根服务 PID 1）。
//!
//! 启动与监督拓扑（确定性 PID 落位，零占位填充进程）：
//! - 微内核预重定位直装根账本持有者：`0=idle`（1×4KiB RX）、`1=service-pm`（PIE）、`2=service-mm`（PIE）
//! - `service-pm` 从只读 `system-services.bin`（`0x89A0_0000`）按 4 KiB W^X PIE 顺序拉起并监督：
//!   `3=service-ipc-reg`（授予 `KCAP_MINT_GRANT`）-> `4=service-store` & `5=service-blk`
//!   -> 恢复持久化 `SystemPolicy` -> `6=service-vfs` -> 初始化 `/data`、`/safe`
//!   -> `7=service-assembler` -> `8=service-net` -> `9=/bin/shell`（用户进程槽 `10..32`）。

#![no_std]
#![no_main]

use core::cell::UnsafeCell;
use core::panic::PanicInfo;

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
#[export_name = "_start"]
pub extern "C" fn __service_entry() -> ! {
    rust_main()
}

use net::echo::EchoSamples;
use shared::boot_bundle::{BootBundleHeader, BOOT_BUNDLE_GPA, BOOT_BUNDLE_MAGIC};
use shared::{
    startup, stdin, stdout, Error, Message, DEATH_CAUSE_OFF, DEATH_STATUS_OFF, FAULT_ACTION_KILL,
    FAULT_ACTION_RESUME, HANDLE_RIGHT_GRANT, HANDLE_RIGHT_SEND, MAGIC_DEATH, MAGIC_INTERRUPT,
    MAGIC_PAGE_FAULT, MAX_PROCS, PAGE_PERM_R, PAGE_PERM_RW, USER_STACK_ELASTIC_MIN_VA,
    USER_STACK_GUARD_VA, USER_STACK_TOP_VA, WATCH_OP_CLEAR, WATCH_OP_REGISTER, WEIGHT_PROC_BG,
    WEIGHT_PROC_FG,
};
use sos_services::action_view::{
    decode_action_mutation, decode_action_query_reply, encode_action_mutation,
    encode_action_query_by_name, ActionEntry, ActionMutation, ActionTarget, ActionView,
    MAX_ACTIONS,
};
use sos_services::asm_protocol::{
    compute_qbox_mac, QuarantineReport, CMD_ACTIVE_PACKAGES, CMD_BOOT_GRAPH, QBOX_REPORT_WIRE_LEN,
    QBOX_VERDICT_CAP_DENIED, QBOX_VERDICT_EXIT_NONZERO, QBOX_VERDICT_FAULT, QBOX_VERDICT_LOAD_ERR,
    QBOX_VERDICT_PASS, QBOX_VERDICT_TIMEOUT,
};
use sos_services::bin_protocol::{
    sealed_bin_app, BIN_APPS, CMD_EXEC, EXEC_GO_MAGIC, IMAGE_CAP, TAG_CAPS, TAG_DMESG,
    TAG_FASTFETCH, TAG_FREE, TAG_KILL, TAG_LSDEV, TAG_PS, TAG_RUN, TAG_SHELL, TAG_SHUTDOWN,
    TAG_TOP, TAG_UPTIME, TAG_WS,
};
use sos_services::blk_protocol::{
    BLK_MMIO_VA, BLK_PID, BLK_W_VA, BLK_W_VA_PM, CMD_SHUTDOWN as CMD_BLK_SHUTDOWN,
    GO_MAGIC as BLK_GO_MAGIC, NAME_BLK, RAMDISK_GPA_BASE, RAMDISK_VBASE, RAMDISK_VSIZE,
};
use sos_services::cap_policy::{
    decode_blueprint_wire, decode_policy_wire, decode_tmpl_apply_req, decode_tmpl_register_req,
    encode_blueprint_wire, encode_policy_wire, encode_tmpl_get_reply, ms_to_ticks, tmpl_sub_op,
    BlueprintWire, SystemGate, TemplateTable, ALL_USER_CAP_MASK, BASE_CAP_MASK,
    BLUEPRINT_WIRE_MAX, BP_ALL_FLAGS, BP_FLAG_HAS_EXP, BP_FLAG_HAS_MAX_TTL,
    BP_FLAG_HAS_PACKAGES, BP_FLAG_HAS_USER_CAPS, MAX_WORKSPACES, POLICY_WIRE_MAX,
};
use sos_services::cap_protocol::{
    CAP_FS_READ, CAP_FS_WRITE, CAP_IPC_USE, CAP_QUERY_PACKAGE_OFF, CAP_SAFE_ACCESS,
    CAP_TARGET_CALLER_SHELL, CAP_TARGET_USER, CMD_CAP_GRANT, CMD_CAP_GRANT_SCOPED,
    CMD_CAP_LIST_GRANTS, CMD_CAP_QUERY, CMD_CAP_QUERY_SCOPED, CMD_CAP_REVOKE,
    CMD_CAP_REVOKE_SCOPED, CMD_CAP_TEMPLATE, CMD_PKG_SAFE, CMD_SYSTEM_POLICY, CMD_SYSTEM_REQUEST,
    CMD_SYSTEM_TICKET, PKG_SAFE_GRANT, PKG_SAFE_NAME_MAX, PKG_SAFE_REVOKE,
    SYS_OP_SET_EXPERIMENTAL, SYS_OP_SET_MAX_SAFE_TTL, SYS_OP_SET_USER_CAPS,
    SYS_OP_SET_WS_QUOTA, TMPL_OP_APPLY, TMPL_OP_GET, TMPL_OP_REGISTER, USER_ID,
};
use sos_services::grant::{
    decode_scoped_grant_req, decode_scoped_query_req, decode_scoped_revoke_req,
    encode_list_entry_reply, encode_list_principal_reply, encode_scoped_query_reply,
    encode_scoped_query_reply_pkg, path_within_prefix, GrantScope, GrantTable, ListedGrantInfo,
    Principal, QueryScope, ScopedGrant, GRANT_MAX_DEPTH, GRANT_SAMPLE_MAX, LIST_GRANTS_OP_ENTRY,
    LIST_GRANTS_OP_PRINCIPAL, TARGET_CALLER_SHELL_U16, TARGET_USER_U16,
};
use sos_services::console::{
    audit_bytes, audit_dec, audit_hex8, audit_str, klog, klog_dec, putdec, puthex, putstr,
};
use sos_services::aslr::{AslrStream, EntropyQuality};
use sos_services::demo_protocol::CMD_NET_DEMO;
use sos_services::elf::{
    detect_format, BinaryFormat, ElfPlan, INITIAL_STACK_PAGES, MAX_MAPPED_PAGES,
    PAGE_SIZE as ELF_PAGE_SIZE, PIE_DEFAULT_BASE, STACK_BOTTOM_VA, STACK_TOP_VA,
};
use sos_services::exec_protocol::{
    EXEC_MODULE_MAX, EXEC_MODULE_OFF, EXEC_W_VA, EXPECTED_INSTRUCTIONS, EXPECTED_PRINTS,
    GO_MAGIC as EXEC_GO_WASM, RESULT_EXEC_ERROR, RESULT_MAGIC as EXEC_RESULT_MAGIC, RESULT_OK,
};
use sos_services::mm_protocol::{
    ALLOC_PAGE_CONSUME_COMMIT, CACHE_DROP_ALL, CACHE_OP_DROP, CMD_ALLOC, CMD_ALLOC_PAGE,
    CMD_FREE, CMD_FREE_PAGE, CMD_LEASE_BIND, CMD_MAP, CMD_MM_CACHE, CMD_MM_COMMIT, CMD_MM_SHRINK,
    CMD_RECLAIM, CMD_SHUTDOWN as CMD_MM_SHUTDOWN, COMMIT_OP_QUERY, COMMIT_OP_SET,
    ELASTIC_STACK_RESERVE_PAGES, PERM_R, PERM_RW, PERM_RX,
};
use sos_services::net_protocol::{
    CHANNEL_SIMULATED, CHANNEL_VIRTIO, CMD_METRICS as CMD_NET_METRICS, CMD_RECV as CMD_NET_RECV,
    CMD_SEND as CMD_NET_SEND, CMD_SHUTDOWN as CMD_NET_SHUTDOWN, CMD_SWITCH as CMD_NET_SWITCH,
    ERR_NOT_READY, ERR_SUCCESS as NET_ERR_SUCCESS, ETHERTYPE_POC, FRAMES_PER_ROUND, FRAME_LEN,
    GO_MAGIC as NET_GO_MAGIC, NAME_NET, NET_DMA_VA, NET_MMIO_VA, NET_PID, NET_SCRATCH_VA,
    NET_W_VA,
};
use sos_services::package_image::{
    boot_catalog, ActiveSelection, Carrier, CatalogEntry, DynPkgTable, UnifiedCatalog,
    CACHE_GPA as PKG_CACHE_GPA, CACHE_VA as PKG_CACHE_VA, DYN_PKG_INSTALL_HDR_LEN,
    DYN_PKG_SLOT_BASE,
};
use sos_services::pm_caps::{AppPackage, ProcessCaps};
use sos_services::pm_protocol::{
    encode_dev_list_entry_reply, encode_dev_list_summary_reply, encode_job_info_reply,
    encode_proc_maps_reply, encode_proc_stats_reply, encode_thread_list_reply, JobInfo,
    ProcMapInfo, ProcStats, ThreadListEntry, BLUEPRINT_OP_CLEAR, BLUEPRINT_OP_STAGE,
    BLUEPRINT_OP_STATUS, CMD_BLUEPRINT, CMD_CHECK_HANDLE, CMD_DEV_LIST, CMD_DROP_CACHES,
    CMD_EXEC_BG, CMD_INJECT_FAULT, CMD_KILL_JOB, CMD_LIST_JOBS, CMD_MIRROR_ACTION, CMD_PIPE_GO,
    CMD_PIPE_STAGE, CMD_PROC_MAPS, CMD_PROC_STATS, CMD_QUARANTINE_TRIAL, CMD_SHELL_INIT,
    CMD_SUPERVISE_FAULT, CMD_SYSTEM_SHUTDOWN, CMD_THREAD_LIST, CMD_WAIT_JOB, CMD_WS_OP,
    DEV_LIST_OP_ENTRY, DEV_LIST_OP_SUMMARY, IP_PID, JOB_NAME_MAX, JOB_STATE_DONE,
    JOB_STATE_RUNNING, KILL_TARGET_JOB, KILL_TARGET_PID, LIST_JOBS_OP_GET, LIST_JOBS_OP_REAP,
    MAGIC_WITHDRAW, MAGIC_WITHDRAW_ACK, MAX_JOBS, MAX_SHELL_SESSIONS, MM_PID, PM_PID,
    SHELL_INIT_FLAG_FIRST_BOOT, SHELL_INIT_FLAG_TOP_LEVEL,
};
use sos_services::protocol::{CMD_CREATE, CMD_EXIT_REQUEST};
use sos_services::reg_protocol::{
    CMD_ACTION_QUERY, CMD_ACTION_SET, CMD_DEREG_PROC, CMD_LOOKUP, CMD_REGISTER, CMD_REG_OP,
    CMD_SET_EXPERIMENTAL, CMD_SHUTDOWN as CMD_REG_SHUTDOWN, CMD_VALIDATE_GRAPH, NAME_MM, NAME_PM,
};
use sos_services::schema::{
    encode_reg_op, OpcodeSpec, BLK_OPS, MM_OPS, NET_OPS, PM_OPS, SCHEMA_VERSION, STORE_OPS, VFS_OPS,
};
use sos_services::service_image::boot_service_image;
use sos_services::shell_protocol::{
    script_offset, APP_CRASH, APP_HELLO, APP_NET, APP_PATH, APP_VA_PM, APP_WASM, ARGC_MAX,
    ARGV_MAX, ARGV_OFF, CMD_LAUNCH, CMD_PS, CMD_RUN, CRASH_LEN, ENV_OFF, EXEC_FLAG_CAPTURE,
    HELLO_LEN, LAST_STATUS_FAULT, LAST_STATUS_OFF, PIPE_BUF_OFF, SHELL_CWD_OFF,
    SHELL_CWD_SLOT_SIZE, SHELL_PID, SHELL_SESS_EXEC_VA_PM_BASE, SHELL_SESS_W_VA_PM_BASE,
    SHELL_W_VA, STDOUT_OFF, WHICH_CRASH, WHICH_HELLO,
};
use sos_services::store_protocol::{
    ASM_PID, CMD_CHECKOUT, CMD_DYN_PKG_INSTALL, CMD_GO, CMD_LOAD_BLUEPRINT, CMD_LOAD_PACKAGES,
    CMD_LOAD_POLICY, CMD_SAVE_BLUEPRINT, CMD_SAVE_PACKAGES, CMD_SAVE_POLICY,
    CMD_SHUTDOWN as CMD_ST_SHUTDOWN, ERR_SUCCESS as STORE_ERR_SUCCESS, IMAGE_VA, MAGIC_GO,
    MAGIC_GO_F1, MAGIC_PREP_READY, MAGIC_STORE_READY, MEGAPAGE, NAME_STOR, STORE_SECTOR_VA,
    ST_PID,
};
use sos_services::syscall;
use sos_services::vfs_protocol::{
    CMD_COMMIT_OVERLAY, CMD_MKDIR, CMD_PROC_EXIT, CMD_READ, CMD_SHUTDOWN as CMD_VFS_SHUTDOWN,
    DATA_OFF, ERR_CAP_DENIED, ERR_EXISTS, ERR_NOENT, FS_CONTENT_MAX, GO_MAGIC as VFS_GO_MAGIC,
    NAME_VFS, PATH_OFF, READ_FOR_PID_OFF, VFS_PID,
};

/// 与 `sos-kernel/src/proc.rs::KCAP_MINT_GRANT` 严格一致的内核句柄铸造/转授委托位（仅授予 `IP_PID`）。
const KCAP_MINT_GRANT: usize = 1 << 3;

const PENDING_MAX: usize = 32;
const PIPE_STAGES_MAX: usize = 4;

/// 文件系统会话期授权截止时间（永不因时钟流逝失效，仍可经 `cap_revoke` 或模板即时撤销）。
const FS_GRANT_DEADLINE: u64 = u64::MAX;

/// PM 自身地址空间内的瞬时/长驻映射窗口（互不重叠，均 2MiB 对齐）。
const ROOT_INIT_VA_PM: usize = 0x50E0_0000;
const ARGV_SRC_VA_PM: usize = 0x5100_0000;
const NET_W_VA_PM: usize = 0x5120_0000;
const NET_DMA_VA_PM: usize = 0x5140_0000;
const POLICY_SCRATCH_VA_PM: usize = 0x5160_0000;
const WASM_W_VA_PM: usize = 0x5180_0000;
const BLUEPRINT_CLIENT_VA_PM: usize = 0x51A0_0000;
/// PM 装载 4KiB W^X 页时的独立单页映射窗口（不与任何 2MiB 大页槽重叠）。
const PAGE_SCRATCH_VA_PM: usize = 0x5200_0000;

/// 按需网络轮次在 shell 块内的帧缓冲偏移（位于空闲高位，不触碰 shell 栈/PATH/DATA/ENV/PIPE）。
const NET_TX_OFF: usize = 0x3_0000;
const NET_RX_OFF: usize = 0x3_4000;
const NET_RECV_RETRY_MAX: usize = 200_000;
const EXIT_STATUS_SIGINT: u32 = 130;
const EXIT_STATUS_SIGKILL: u32 = 137;

const _: () = {
    assert!(PIPE_BUF_OFF + stdout::PAGES * ELF_PAGE_SIZE <= NET_TX_OFF);
    assert!(
        PIPE_BUF_OFF + stdout::PAGES * ELF_PAGE_SIZE <= sos_services::shell_protocol::SCRIPT_OFF
    );
    assert!(
        stdout::WASM_BLOCK_OFF + stdout::PAGES * ELF_PAGE_SIZE
            <= sos_services::exec_protocol::EXEC_WASI_SCRATCH_VA - EXEC_W_VA
    );
};

struct U32Cell(UnsafeCell<u32>);
unsafe impl Sync for U32Cell {}

struct UsizeCell(UnsafeCell<usize>);
unsafe impl Sync for UsizeCell {}

struct Snapshots(UnsafeCell<ProcessCaps>);
unsafe impl Sync for Snapshots {}
static SNAPSHOTS: Snapshots = Snapshots(UnsafeCell::new(ProcessCaps::new()));

struct Grants(UnsafeCell<GrantTable>);
unsafe impl Sync for Grants {}
static GRANTS: Grants = Grants(UnsafeCell::new(GrantTable::new()));

struct PolicyCell(UnsafeCell<SystemGate>);
unsafe impl Sync for PolicyCell {}
static POLICY: PolicyCell = PolicyCell(UnsafeCell::new(SystemGate::new()));

struct TmplCell(UnsafeCell<TemplateTable>);
unsafe impl Sync for TmplCell {}

struct MirroredActionsCell(UnsafeCell<ActionView>);
unsafe impl Sync for MirroredActionsCell {}
static MIRRORED_ACTIONS: MirroredActionsCell =
    MirroredActionsCell(UnsafeCell::new(ActionView::new()));
static TEMPLATES: TmplCell = TmplCell(UnsafeCell::new(TemplateTable::new()));

struct RespawnCell(UnsafeCell<[u32; MAX_PROCS]>);
unsafe impl Sync for RespawnCell {}
static RESPAWN_COUNTS: RespawnCell = RespawnCell(UnsafeCell::new([0; MAX_PROCS]));

static APPLIED_BLUEPRINT_REV: U32Cell = U32Cell(UnsafeCell::new(0));
static NEXT_BLUEPRINT_SEQ: U32Cell = U32Cell(UnsafeCell::new(0));

/// K2 + S3 + ADR-T7 进程级观测、PIE 随机基址、标签与弹性栈元数据（零分配静态数组，按 PID 索引）。
#[derive(Clone, Copy)]
struct ProcObs {
    pie_base: usize,
    mapped_pages: u16,
    stack_grows: u16,
    cap_checks: u16,
    cap_denials: u16,
    tag: u32,
    entropy: u8,
    is_pie: bool,
}

impl ProcObs {
    const EMPTY: Self = Self {
        pie_base: 0,
        mapped_pages: 0,
        stack_grows: 0,
        cap_checks: 0,
        cap_denials: 0,
        tag: 0,
        entropy: 0,
        is_pie: false,
    };
}

struct ObsCell(UnsafeCell<[ProcObs; MAX_PROCS]>);
unsafe impl Sync for ObsCell {}
static OBS: ObsCell = ObsCell(UnsafeCell::new([ProcObs::EMPTY; MAX_PROCS]));

struct AslrCell(UnsafeCell<AslrStream>);
unsafe impl Sync for AslrCell {}
static ASLR: AslrCell = AslrCell(UnsafeCell::new(AslrStream::UNINIT));

#[inline]
fn next_pie_load_base(salt: u64) -> usize {
    let jitter = syscall::time();
    unsafe { (*ASLR.0.get()).next_pie_base(salt, jitter) }
}

#[inline]
fn aslr_entropy_code() -> u8 {
    unsafe { (*ASLR.0.get()).quality() as u8 }
}

fn obs_reset(pid: usize) {
    if pid < MAX_PROCS {
        unsafe { (*OBS.0.get())[pid] = ProcObs::EMPTY };
    }
}

fn obs_init_pie_at(pid: usize, mapped_pages: usize, pie_base: usize, entropy: u8) {
    if pid > 0 && pid < MAX_PROCS {
        unsafe {
            let prev_tag = (*OBS.0.get())[pid].tag;
            (*OBS.0.get())[pid] = ProcObs {
                pie_base,
                mapped_pages: mapped_pages.min(u16::MAX as usize) as u16,
                stack_grows: 0,
                cap_checks: 0,
                cap_denials: 0,
                tag: prev_tag,
                entropy,
                is_pie: true,
            };
        }
    }
}

fn obs_set_tag(pid: usize, tag: u32) {
    if pid > 0 && pid < MAX_PROCS {
        unsafe {
            (*OBS.0.get())[pid].tag = tag;
        }
    }
}

fn obs_is_pie(pid: usize) -> bool {
    pid > 0 && pid < MAX_PROCS && unsafe { (*OBS.0.get())[pid].is_pie }
}

fn obs_cap_check(pid: usize, denied: bool) {
    if pid > 0 && pid < MAX_PROCS {
        unsafe {
            let o = &mut (*OBS.0.get())[pid];
            o.cap_checks = o.cap_checks.saturating_add(1);
            if denied {
                o.cap_denials = o.cap_denials.saturating_add(1);
            }
        }
    }
}

/// 并发 Shell 作业表（1 个前台 + 最多 7 个后台 `&` 作业，按 `owner_shell_pid` 归属会话）。
#[derive(Clone, Copy)]
struct JobEntry {
    used: bool,
    owner_shell_pid: usize,
    job_id: u16,
    pid: usize,
    is_bg: bool,
    waiting_fg_reply: bool,
    state: u8,
    exit_status: u32,
    name_len: u8,
    name: [u8; JOB_NAME_MAX],
}

impl JobEntry {
    const EMPTY: Self = Self {
        used: false,
        owner_shell_pid: 0,
        job_id: 0,
        pid: 0,
        is_bg: false,
        waiting_fg_reply: false,
        state: 0,
        exit_status: 0,
        name_len: 0,
        name: [0; JOB_NAME_MAX],
    };

    fn to_info(&self) -> JobInfo {
        JobInfo {
            job_id: self.job_id,
            pid: self.pid as u16,
            state: self.state,
            is_bg: self.is_bg,
            exit_status: self.exit_status,
            name_len: self.name_len,
            name: self.name,
        }
    }
}

struct JobsCell(UnsafeCell<[JobEntry; MAX_JOBS]>);
unsafe impl Sync for JobsCell {}
static JOBS: JobsCell = JobsCell(UnsafeCell::new([JobEntry::EMPTY; MAX_JOBS]));
static NEXT_JOB_ID: U32Cell = U32Cell(UnsafeCell::new(1));

/// 并发多级管道装配暂存表（`CMD_PIPE_STAGE` 逐级装入，`CMD_PIPE_GO` 统一绑定内核管道并并发启动）。
#[derive(Clone, Copy)]
struct StagedPipeStage {
    pid: usize,
    tag: u32,
    pie_base: usize,
    entry_va: usize,
    base_pages: usize,
    flags: u32,
    stdin_len: usize,
    argv_len: usize,
    argv: [u8; ARGV_MAX],
}

impl StagedPipeStage {
    const EMPTY: Self = Self {
        pid: 0,
        tag: 0,
        pie_base: 0,
        entry_va: 0,
        base_pages: 0,
        flags: 0,
        stdin_len: 0,
        argv_len: 0,
        argv: [0; ARGV_MAX],
    };
}

struct PipeStaging {
    active: bool,
    owner_shell_pid: usize,
    total: usize,
    staged: usize,
    stages: [StagedPipeStage; PIPE_STAGES_MAX],
}

impl PipeStaging {
    const EMPTY: Self = Self {
        active: false,
        owner_shell_pid: 0,
        total: 0,
        staged: 0,
        stages: [StagedPipeStage::EMPTY; PIPE_STAGES_MAX],
    };
}

struct PipeStagingCell(UnsafeCell<PipeStaging>);
unsafe impl Sync for PipeStagingCell {}
static PIPE_STAGING: PipeStagingCell = PipeStagingCell(UnsafeCell::new(PipeStaging::EMPTY));

/// 当前正在运行的前台并发内核管道状态（归属于对应 `ShellSession`）。
#[derive(Clone, Copy)]
struct ActivePipeline {
    active: bool,
    count: usize,
    pids: [usize; PIPE_STAGES_MAX],
    alive: [bool; PIPE_STAGES_MAX],
    last_status: u32,
    last_pid: usize,
}

impl ActivePipeline {
    const EMPTY: Self = Self {
        active: false,
        count: 0,
        pids: [0; PIPE_STAGES_MAX],
        alive: [false; PIPE_STAGES_MAX],
        last_status: 0,
        last_pid: 0,
    };
}

// 仅包装器启动的 ELF 延后回复。SEND 句柄绑定本代调用者，PID 被复用也不会误投。
const NO_REPLY_SLOT: usize = usize::MAX;
/// 嵌套子 Shell 注意力基线权重（低于 `WEIGHT_PROC_FG = 400`，避免 `Ctrl-C` 误杀子 Shell 自身，同时高于后台 `50`）。
const WEIGHT_SUBSHELL: usize = 300;

/// ADR-T6 多会话可重入 `/bin/shell` 会话表项（槽 0 为常驻自愈顶层会话，槽 1..3 为嵌套子会话）。
#[derive(Clone, Copy)]
struct ShellSession {
    active: bool,
    initialized: bool,
    is_top_level: bool,
    pid: usize,
    w_hpa: usize,
    fg_pid: usize,
    fg_img_hpa: usize,
    fg_w_hpa: usize,
    fg_name: u32,
    fg_native: bool,
    fg_flags: u32,
    fg_stdin_len: usize,
    fg_env_off: usize,
    fg_env_len: usize,
    j_app_pid: usize,
    j_app_hpa: usize,
    j_app_name: u32,
    j_app_reply_slot: usize,
    active_pipeline: ActivePipeline,
}

impl ShellSession {
    const EMPTY: Self = Self {
        active: false,
        initialized: false,
        is_top_level: false,
        pid: 0,
        w_hpa: 0,
        fg_pid: 0,
        fg_img_hpa: 0,
        fg_w_hpa: 0,
        fg_name: 0,
        fg_native: false,
        fg_flags: 0,
        fg_stdin_len: 0,
        fg_env_off: 0,
        fg_env_len: 0,
        j_app_pid: 0,
        j_app_hpa: 0,
        j_app_name: 0,
        j_app_reply_slot: NO_REPLY_SLOT,
        active_pipeline: ActivePipeline::EMPTY,
    };
}

struct SessionsCell(UnsafeCell<[ShellSession; MAX_SHELL_SESSIONS]>);
unsafe impl Sync for SessionsCell {}
static SESSIONS: SessionsCell =
    SessionsCell(UnsafeCell::new([ShellSession::EMPTY; MAX_SHELL_SESSIONS]));

static SHUTDOWN_STEP: U32Cell = U32Cell(UnsafeCell::new(0));
static SYSTEM_SHUTTING_DOWN: U32Cell = U32Cell(UnsafeCell::new(0));
static TOP_SHELL_FIRST_BOOT_PENDING: U32Cell = U32Cell(UnsafeCell::new(1));

static BLK_W_HPA: UsizeCell = UsizeCell(UnsafeCell::new(0));
static NET_W_HPA: UsizeCell = UsizeCell(UnsafeCell::new(0));
static NET_DMA_HPA: UsizeCell = UsizeCell(UnsafeCell::new(0));

#[inline]
const fn shell_sess_pm_va(idx: usize) -> usize {
    SHELL_SESS_W_VA_PM_BASE + idx * MEGAPAGE
}

#[inline]
const fn shell_sess_exec_va(idx: usize) -> usize {
    SHELL_SESS_EXEC_VA_PM_BASE + idx * MEGAPAGE
}

fn session_idx_by_pid(pid: usize) -> Option<usize> {
    if pid == 0 {
        return None;
    }
    unsafe {
        (&*SESSIONS.0.get())
            .iter()
            .position(|s| s.active && s.pid == pid)
    }
}

fn is_shell_session(pid: usize) -> bool {
    session_idx_by_pid(pid).is_some()
}

fn top_shell_pid() -> usize {
    unsafe {
        let s0 = (&*SESSIONS.0.get())[0];
        if s0.active {
            s0.pid
        } else {
            SHELL_PID
        }
    }
}

fn session_idx_by_fg_pid(pid: usize) -> Option<usize> {
    if pid == 0 {
        return None;
    }
    unsafe {
        (&*SESSIONS.0.get())
            .iter()
            .position(|s| s.active && s.fg_pid == pid)
    }
}

fn session_idx_by_j_app_pid(pid: usize) -> Option<usize> {
    if pid == 0 {
        return None;
    }
    unsafe {
        (&*SESSIONS.0.get())
            .iter()
            .position(|s| s.active && s.j_app_pid == pid)
    }
}

fn session_idx_by_pipe_pid(pid: usize) -> Option<(usize, usize)> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let sessions = &*SESSIONS.0.get();
        for (si, s) in sessions.iter().enumerate() {
            if s.active && s.active_pipeline.active {
                for k in 0..s.active_pipeline.count {
                    if s.active_pipeline.alive[k] && s.active_pipeline.pids[k] == pid {
                        return Some((si, k));
                    }
                }
            }
        }
    }
    None
}

/// 根据命令发起者（`Shell` 自身、前台工具、`/bin/run` 包装器、管道阶段或后台作业）定位其所属 `ShellSession` 索引。
fn owner_session_idx(caller_pid: usize) -> Option<usize> {
    session_idx_by_pid(caller_pid)
        .or_else(|| session_idx_by_fg_pid(caller_pid))
        .or_else(|| session_idx_by_j_app_pid(caller_pid))
        .or_else(|| session_idx_by_pipe_pid(caller_pid).map(|(si, _)| si))
        .or_else(|| {
            let owner = unsafe {
                (&*JOBS.0.get())
                    .iter()
                    .find(|j| j.used && j.pid == caller_pid)
                    .map(|j| j.owner_shell_pid)
            }?;
            session_idx_by_pid(owner)
        })
}

fn resolve_caller_shell_pid(sender: usize) -> usize {
    if let Some(si) = owner_session_idx(sender) {
        unsafe { (&*SESSIONS.0.get())[si].pid }
    } else {
        top_shell_pid()
    }
}

/// 判断发起者是否归属于顶层登录会话（`SESSIONS[0]`，`is_top_level == true`）且非受限包进程。
/// 嵌套子 Shell（`SESSIONS[1..3]`）及其派生的 `/bin/caps`、`/bin/ws` 等命令严格返回 `false`，
/// 从根源阻断子会话绕过 `GrantTable` 单调继承边界自提权或篡改系统级策略。
fn caller_in_top_level_session(sender: usize) -> bool {
    process_package(sender).is_none()
        && owner_session_idx(sender)
            .is_some_and(|si| unsafe { (&*SESSIONS.0.get())[si].is_top_level })
}

/// 判断发起者是否有权管理目标进程 `target`（顶层会话可管理任意用户进程；嵌套子会话仅限自身会话及名下子作业）。
fn caller_can_manage_target(sender: usize, target: usize) -> bool {
    if caller_in_top_level_session(sender) {
        return true;
    }
    let Some(caller_si) = owner_session_idx(sender) else {
        return false;
    };
    if owner_session_idx(target) == Some(caller_si) {
        return true;
    }
    let caller_shell = unsafe { (&*SESSIONS.0.get())[caller_si].pid };
    unsafe {
        (&*JOBS.0.get())
            .iter()
            .any(|j| j.used && j.owner_shell_pid == caller_shell && j.pid == target)
    }
}

/// 封存 `/bin/*` 系统工具存放在只读启动 `system_image` 中，作为 OS 控制面按 `CAP_IPC_USE`（对 `pm  `）门控派生；
/// 同时对活跃 `ShellSession` 始终保留 `/bin/caps` 与 `/bin/shutdown` 紧急恢复/关机能力，杜绝 `minimal` 模板锁死会话或迫使 Shell 自提权。
fn check_sealed_bin_exec_cap(sender: usize, tag: u32) -> Error {
    if matches!(tag, TAG_CAPS | TAG_SHUTDOWN) && is_shell_session(sender) {
        return Error::Success;
    }
    cap_query_scoped_impl(
        sender,
        CAP_IPC_USE,
        &QueryScope::ServiceTag(NAME_PM.to_le_bytes()),
    )
    .0
}

struct MsgCell(UnsafeCell<Message>);
unsafe impl Sync for MsgCell {}
static REPLY: MsgCell = MsgCell(UnsafeCell::new(Message::new()));
static IN_PAGE_FAULT: U32Cell = U32Cell(UnsafeCell::new(0));

struct PendingQueue(UnsafeCell<[Message; PENDING_MAX]>);
unsafe impl Sync for PendingQueue {}
static PENDING: PendingQueue = PendingQueue(UnsafeCell::new([Message::new(); PENDING_MAX]));
static PENDING_COUNT: UsizeCell = UsizeCell(UnsafeCell::new(0));

fn init_root_boot_obs() {
    assert_ok(
        syscall::map_page(PM_PID, PAGE_SCRATCH_VA_PM, BOOT_BUNDLE_GPA, PAGE_PERM_R),
        "pm boot bundle map",
    );
    let (magic, pm_pages, mm_pages) = unsafe {
        let hdr = &*(PAGE_SCRATCH_VA_PM as *const BootBundleHeader);
        (
            core::ptr::read_volatile(&hdr.magic),
            core::ptr::read_volatile(&hdr.pm.page_count) as usize,
            core::ptr::read_volatile(&hdr.mm.page_count) as usize,
        )
    };
    let _ = syscall::unmap_page(PM_PID, PAGE_SCRATCH_VA_PM);
    assert!(magic == BOOT_BUNDLE_MAGIC, "invalid boot bundle magic");
    let ws = current_ws_id();
    let boot_ticks = syscall::time();
    unsafe {
        *ASLR.0.get() = AslrStream::init_degraded(
            ws,
            boot_ticks,
            ((pm_pages as u64) << 16) ^ (mm_pages as u64) ^ (BOOT_BUNDLE_GPA as u64),
        );
    }
    klog("[service-pm][aslr] 4KiB PIE randomization active (arena=0x44000000..0x4fe00000, mode=DegradedNoEntropy)\n");
    obs_init_pie_at(
        PM_PID,
        pm_pages,
        PIE_DEFAULT_BASE,
        EntropyQuality::FixedBoot as u8,
    );
    obs_set_tag(PM_PID, NAME_PM);
    obs_init_pie_at(
        MM_PID,
        mm_pages,
        PIE_DEFAULT_BASE,
        EntropyQuality::FixedBoot as u8,
    );
    obs_set_tag(MM_PID, NAME_MM);
    assert_ok(
        syscall::watch(MM_PID, WATCH_OP_REGISTER as usize),
        "watch service-mm",
    );
}

#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    cap_snapshot_system(PM_PID);
    cap_snapshot_system(MM_PID);
    init_root_boot_obs();

    // 仅向授权系统服务私密只读映射物理包目录（0x8960_0000 -> 0x4100_0000）：
    // PM / IP / ST / VFS / ASM 及按需 WASM 执行器 service-exec；绝不映射至 Shell 或用户进程。
    assert_ok(
        syscall::map_block(PM_PID, PKG_CACHE_VA, PKG_CACHE_GPA, PERM_R),
        "pm catalog map",
    );

    boot_services();
    klog("[service-pm] ready (root services, supervised tree & /bin/shell started)\n");

    loop {
        let msg = next_msg();
        let sender = msg.sender as usize;

        if msg.payload[0..4] == MAGIC_DEATH.to_le_bytes() {
            handle_death_record(&msg);
            continue;
        }
        if msg.payload[0..4] == MAGIC_PAGE_FAULT.to_le_bytes() {
            // 仅信任微内核合成的缺页上调（sender == 0），拒绝任何用户进程伪造！
            if sender == 0 {
                service_page_fault(&msg);
            }
            continue;
        }
        if msg.payload[0..4] == MAGIC_INTERRUPT.to_le_bytes() {
            // 仅信任微内核合成的前台 Ctrl-C 或跨工作区优雅下电唤醒通知（sender == 0）。
            if sender == 0 {
                handle_interrupt();
            }
            continue;
        }
        if unsafe { *SYSTEM_SHUTTING_DOWN.0.get() == 0 && *SHUTDOWN_STEP.0.get() == 0 }
            && msg.payload[0] != CMD_SYSTEM_SHUTDOWN
            && !unsafe { (&*SESSIONS.0.get())[0].active }
            && ws_poweroff_pending()
        {
            begin_system_poweroff(false);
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
            CMD_CAP_QUERY_SCOPED => handle_cap_query_scoped(&msg),
            CMD_CAP_GRANT => handle_cap_grant(&msg),
            CMD_CAP_GRANT_SCOPED => handle_cap_grant_scoped(sender, &msg),
            CMD_CAP_REVOKE => handle_cap_revoke(&msg),
            CMD_CAP_REVOKE_SCOPED => handle_cap_revoke_scoped(sender, &msg),
            CMD_CAP_LIST_GRANTS => handle_cap_list_grants(sender, &msg),
            CMD_PKG_SAFE => handle_pkg_safe(&msg),
            CMD_CAP_TEMPLATE => handle_cap_template(sender, &msg),
            CMD_SYSTEM_TICKET => handle_system_ticket(sender, &msg),
            CMD_SYSTEM_POLICY => handle_system_policy(sender),
            CMD_SYSTEM_REQUEST => handle_system_request(&msg),
            CMD_PS => handle_ps(sender),
            CMD_PROC_STATS => handle_proc_stats(sender, &msg),
            CMD_PROC_MAPS => handle_proc_maps(sender, &msg),
            CMD_THREAD_LIST => handle_thread_list(sender, &msg),
            CMD_RUN => handle_run(sender, &msg),
            CMD_EXEC => handle_exec(sender, &msg),
            CMD_EXEC_BG => handle_exec_bg(sender, &msg),
            CMD_LIST_JOBS => handle_list_jobs(sender, &msg),
            CMD_WAIT_JOB => handle_wait_job(sender, &msg),
            CMD_KILL_JOB => handle_kill_job(sender, &msg),
            CMD_PIPE_STAGE => handle_pipe_stage(sender, &msg),
            CMD_PIPE_GO => handle_pipe_go(sender, &msg),
            CMD_SUPERVISE_FAULT => handle_supervise_fault(sender, &msg),
            CMD_SHELL_INIT => handle_shell_init(sender),
            CMD_SYSTEM_SHUTDOWN => handle_system_shutdown(sender),
            CMD_DEV_LIST => handle_dev_list(sender, &msg),
            CMD_NET_DEMO => handle_net_demo(sender),
            CMD_WS_OP => handle_ws_op(sender, &msg),
            CMD_BLUEPRINT => handle_blueprint(sender, &msg),
            CMD_MIRROR_ACTION => handle_mirror_action(sender, &msg),
            CMD_DROP_CACHES => handle_drop_caches(sender),
            CMD_QUARANTINE_TRIAL => handle_quarantine_trial(sender, &msg),
            CMD_CHECK_HANDLE => handle_check_handle(sender),
            other => {
                klog("[service-pm] unknown command ");
                klog_dec(other as usize);
                klog(" from pid ");
                klog_dec(sender);
                klog("\n");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 系统服务 4 KiB W^X PIE 装载、启动序列（3..=9）与 F5 监督树恢复
// ---------------------------------------------------------------------------

fn current_ws_id() -> usize {
    let (err, data) = syscall::workspace(shared::WS_OP_SELF as usize, 0, 0);
    assert!(err == Error::Success, "WS_OP_SELF failed");
    data & 0xff
}

fn gpa_to_hpa(gpa: usize) -> usize {
    let (err, hpa) = syscall::workspace(shared::WS_OP_GPA_TO_HPA as usize, gpa, 0);
    if err != Error::Success || hpa == 0 {
        putstr("[service-pm] PANIC: WS_OP_GPA_TO_HPA failed for GPA ");
        puthex(gpa);
        putstr(" err=");
        putdec(err as usize);
        putstr("\n");
        loop {}
    }
    hpa
}

/// 从只读 `system-services.bin` 按 4 KiB W^X PIE 装载系统服务至确定性槽位（保持 Suspended 以便调用方补充私有映射后启动）。
fn spawn_service_pie(name: &str, expect_pid: usize, kcaps: usize) -> usize {
    let elf_bytes = boot_service_image()
        .and_then(|img| img.find(name))
        .unwrap_or_else(|| panic!("missing system service PIE in service_image"));
    let pie_base = next_pie_load_base((expect_pid as u64) ^ ((elf_bytes.len() as u64) << 12));
    let plan = ElfPlan::parse(elf_bytes, pie_base)
        .unwrap_or_else(|_| panic!("invalid system service PIE ELF"));
    assert!(
        !plan
            .pages()
            .iter()
            .any(|p| (USER_STACK_GUARD_VA..USER_STACK_TOP_VA).contains(&p.va)),
        "service PIE overlaps stack/guard VA"
    );

    let (err, pid) = syscall::process_create(0, kcaps, plan.entry_va);
    if err != Error::Success || pid != expect_pid {
        putstr("[service-pm] PANIC: spawn PIE mismatch for ");
        putstr(name);
        putstr(" (got pid ");
        putdec(pid);
        putstr(", err ");
        putdec(err as usize);
        putstr(")\n");
        loop {}
    }

    assert_ok(
        mm_commit_set(pid, ELASTIC_STACK_RESERVE_PAGES),
        "service PIE elastic stack commit",
    );

    let mut page_buf = [0u8; ELF_PAGE_SIZE];
    for spec in plan.pages() {
        if plan.fill_page(elf_bytes, spec.va, &mut page_buf).is_err() {
            panic!("service PIE fill_page failed");
        }
        let page_gpa = mm_alloc_page(pid, spec.va, PAGE_SCRATCH_VA_PM)
            .unwrap_or_else(|| panic!("service PIE alloc elf page failed"));
        unsafe {
            core::ptr::copy_nonoverlapping(
                page_buf.as_ptr(),
                PAGE_SCRATCH_VA_PM as *mut u8,
                ELF_PAGE_SIZE,
            );
        }
        let _ = syscall::unmap_page(PM_PID, PAGE_SCRATCH_VA_PM);
        assert_ok(
            syscall::map_page(pid, spec.va, page_gpa, spec.perm),
            "service PIE map elf page",
        );
    }

    for i in 0..INITIAL_STACK_PAGES {
        let sva = STACK_BOTTOM_VA + i * ELF_PAGE_SIZE;
        let sgpa = mm_alloc_page(pid, sva, 0)
            .unwrap_or_else(|| panic!("service PIE alloc stack page failed"));
        assert_ok(
            syscall::map_page(pid, sva, sgpa, PAGE_PERM_RW),
            "service PIE map stack page",
        );
    }

    cap_snapshot_system(pid);
    obs_init_pie_at(
        pid,
        plan.pages().len() + INITIAL_STACK_PAGES,
        pie_base,
        aslr_entropy_code(),
    );
    assert_ok(
        syscall::watch(pid, WATCH_OP_REGISTER as usize),
        "service PIE watch",
    );
    plan.entry_va
}

/// 同步向 `service-ipc-reg` 注册提供者并逐页（2 条/消息，`want_reply=true`）发布类型化指令 Schema。
fn pm_seed_schema(tag: u32, owner_pid: usize, specs: &[OpcodeSpec], register_provider: bool) {
    if register_provider {
        let mut req = Message::new();
        req.payload[0] = CMD_REGISTER;
        req.payload[4..8].copy_from_slice(&tag.to_le_bytes());
        req.payload[8..12].copy_from_slice(&(owner_pid as u32).to_le_bytes());
        assert_ok(syscall::ipc_send(IP_PID, &req), "pm seed register send");
        let rep = j_wait_msg(|m| m.sender as usize == IP_PID && m.payload[0] == CMD_REGISTER);
        assert!(payload_u32(&rep, 4) == 0, "pm seed register rejected");
    }
    let mut idx = 0usize;
    while idx < specs.len() {
        let end = (idx + 2).min(specs.len());
        let mut msg = Message::new();
        encode_reg_op(
            &mut msg.payload,
            tag,
            owner_pid as u32,
            SCHEMA_VERSION,
            true,
            &specs[idx..end],
        );
        assert_ok(syscall::ipc_send(IP_PID, &msg), "pm seed reg_op send");
        let rep = j_wait_msg(|m| m.sender as usize == IP_PID && m.payload[0] == CMD_REG_OP);
        assert!(payload_u32(&rep, 4) == 0, "pm seed reg_op rejected");
        idx = end;
    }
}

fn boot_ip_service() {
    let ip_entry = spawn_service_pie("service-ipc-reg", IP_PID, KCAP_MINT_GRANT);
    assert_ok(
        syscall::map_block(IP_PID, PKG_CACHE_VA, PKG_CACHE_GPA, PERM_R),
        "ip catalog map",
    );
    assert_ok(
        syscall::process_start(IP_PID, ip_entry, STACK_TOP_VA),
        "ip start",
    );
    pm_seed_schema(NAME_PM, PM_PID, PM_OPS, true);
    pm_seed_schema(NAME_MM, MM_PID, MM_OPS, true);
}

fn configure_and_start_blk(blk_entry: usize, blk_w: usize, ws: usize) {
    assert_ok(
        syscall::map_block(BLK_PID, BLK_W_VA, blk_w, PERM_RW),
        "blk W map",
    );
    for i in 0..(RAMDISK_VSIZE / MEGAPAGE) {
        let off = i * MEGAPAGE;
        assert_ok(
            syscall::map_block(BLK_PID, RAMDISK_VBASE + off, RAMDISK_GPA_BASE + off, PERM_RW),
            "blk ramdisk map",
        );
    }
    let (irq_pair, topo_mode) = match syscall::dev_info_ws_assign(ws) {
        Ok(assign)
            if assign.fat_blk_idx != shared::dev_info::DEV_IDX_NONE
                && assign.cas_blk_idx != shared::dev_info::DEV_IDX_NONE =>
        {
            let fat_dev = syscall::dev_info_entry(assign.fat_blk_idx as usize)
                .expect("blk fat dev_info_entry");
            let cas_dev = syscall::dev_info_entry(assign.cas_blk_idx as usize)
                .expect("blk cas dev_info_entry");
            for (i, dev) in [fat_dev, cas_dev].into_iter().enumerate() {
                assert_ok(
                    syscall::map_page(
                        BLK_PID,
                        BLK_MMIO_VA + i * ELF_PAGE_SIZE,
                        dev.mmio_base as usize,
                        PAGE_PERM_RW,
                    ),
                    "blk mmio map",
                );
                if dev.irq != 0 {
                    assert_ok(
                        syscall::irq_bind(dev.irq as usize, BLK_PID),
                        "blk irq bind",
                    );
                }
            }
            ((fat_dev.irq as u32) | ((cas_dev.irq as u32) << 16), 1u32)
        }
        Ok(_) => (0u32, 2u32),
        Err(_) => {
            if let Some(pair) = shared::virt_mmio::BLOCK.get(ws) {
                for (i, &mmio_gpa) in pair.iter().enumerate() {
                    assert_ok(
                        syscall::map_page(
                            BLK_PID,
                            BLK_MMIO_VA + i * ELF_PAGE_SIZE,
                            mmio_gpa,
                            PAGE_PERM_RW,
                        ),
                        "blk mmio map",
                    );
                }
                (0u32, 1u32)
            } else {
                (0u32, 2u32)
            }
        }
    };
    let blk_w_hpa = gpa_to_hpa(blk_w);
    assert_ok(
        syscall::process_start(BLK_PID, blk_entry, STACK_TOP_VA),
        "blk start",
    );
    let mut go = Message::new();
    go.payload[0..4].copy_from_slice(&BLK_GO_MAGIC.to_le_bytes());
    go.payload[4..12].copy_from_slice(&(blk_w_hpa as u64).to_le_bytes());
    go.payload[12..16].copy_from_slice(&irq_pair.to_le_bytes());
    go.payload[16..20].copy_from_slice(&topo_mode.to_le_bytes());
    assert_ok(syscall::ipc_send(BLK_PID, &go), "blk GO send");
    wait_provider_registered(NAME_BLK);
}

fn configure_and_start_store(store_entry: usize, blk_w: usize) {
    assert_ok(
        syscall::map_block(ST_PID, PKG_CACHE_VA, PKG_CACHE_GPA, PERM_R),
        "store catalog map",
    );
    assert_ok(
        syscall::map_page(
            ST_PID,
            STORE_SECTOR_VA,
            blk_w + sos_services::blk_protocol::STORE_SECTOR_OFF,
            PERM_RW,
        ),
        "store sector page",
    );
    assert_ok(
        syscall::process_start(ST_PID, store_entry, STACK_TOP_VA),
        "store start",
    );
    let mut go = Message::new();
    go.payload[0] = CMD_GO;
    go.payload[4..8].copy_from_slice(&MAGIC_GO.to_le_bytes());
    assert_ok(syscall::ipc_send(ST_PID, &go), "store GO send");
    let _ = j_wait_msg(|m| {
        m.sender as usize == ST_PID && m.payload[0..4] == MAGIC_STORE_READY.to_le_bytes()
    });
}

fn boot_vfs_service() {
    let vfs_entry = spawn_service_pie("service-vfs", VFS_PID, 0);
    assert_ok(
        syscall::map_block(VFS_PID, PKG_CACHE_VA, PKG_CACHE_GPA, PERM_R),
        "vfs catalog map",
    );
    assert_ok(
        syscall::process_start(VFS_PID, vfs_entry, STACK_TOP_VA),
        "vfs start",
    );
    let mut go = Message::new();
    go.payload[0..4].copy_from_slice(&VFS_GO_MAGIC.to_le_bytes());
    assert_ok(syscall::ipc_send(VFS_PID, &go), "vfs GO send");
    wait_provider_registered(NAME_VFS);
}

fn boot_asm_service() {
    let asm_entry = spawn_service_pie("service-assembler", ASM_PID, 0);
    assert_ok(
        syscall::map_block(ASM_PID, PKG_CACHE_VA, PKG_CACHE_GPA, PERM_R),
        "asm catalog map",
    );
    assert_ok(
        syscall::process_start(ASM_PID, asm_entry, STACK_TOP_VA),
        "asm start",
    );
    let mut go = Message::new();
    go.payload[0..4].copy_from_slice(&MAGIC_GO_F1.to_le_bytes());
    assert_ok(syscall::ipc_send(ASM_PID, &go), "assembler GO send");
    let _ = j_wait_msg(|m| {
        m.sender as usize == ASM_PID && m.payload[0..4] == MAGIC_PREP_READY.to_le_bytes()
    });
}

fn configure_and_start_net(net_entry: usize, net_w: usize, net_dma: usize, shell_w: usize, ws: usize) {
    assert_ok(
        syscall::map_block(NET_PID, NET_W_VA, net_w, PERM_RW),
        "net W map",
    );
    assert_ok(
        syscall::map_block(NET_PID, NET_DMA_VA, net_dma, PERM_RW),
        "net DMA map",
    );
    assert_ok(
        syscall::map_block(NET_PID, NET_SCRATCH_VA, shell_w, PERM_RW),
        "net scratch map",
    );
    let (go_channel, net_irq) = match syscall::dev_info_ws_assign(ws) {
        Ok(assign) if assign.net_idx != shared::dev_info::DEV_IDX_NONE => {
            let net_dev = syscall::dev_info_entry(assign.net_idx as usize)
                .expect("net dev_info_entry");
            assert_ok(
                syscall::map_page(
                    NET_PID,
                    NET_MMIO_VA,
                    net_dev.mmio_base as usize,
                    PAGE_PERM_RW,
                ),
                "net mmio map",
            );
            if net_dev.irq != 0 {
                assert_ok(
                    syscall::irq_bind(net_dev.irq as usize, NET_PID),
                    "net irq bind",
                );
            }
            (CHANNEL_VIRTIO, net_dev.irq as u32)
        }
        Ok(_) => (CHANNEL_SIMULATED, 0u32),
        Err(_) => {
            if ws == 0 {
                assert_ok(
                    syscall::map_page(NET_PID, NET_MMIO_VA, shared::virt_mmio::NET, PAGE_PERM_RW),
                    "net mmio map",
                );
                (CHANNEL_VIRTIO, 0u32)
            } else {
                (CHANNEL_SIMULATED, 0u32)
            }
        }
    };
    let net_dma_hpa = gpa_to_hpa(net_dma);
    assert_ok(
        syscall::process_start(NET_PID, net_entry, STACK_TOP_VA),
        "net start",
    );
    let mut go = Message::new();
    go.payload[0..4].copy_from_slice(&NET_GO_MAGIC.to_le_bytes());
    go.payload[4..8].copy_from_slice(&go_channel.to_le_bytes());
    go.payload[8..16].copy_from_slice(&(net_dma_hpa as u64).to_le_bytes());
    go.payload[16..20].copy_from_slice(&net_irq.to_le_bytes());
    assert_ok(syscall::ipc_send(NET_PID, &go), "net GO send");
    wait_provider_registered(NAME_NET);
}

fn boot_services() {
    let ws = current_ws_id();

    // 1. service-ipc-reg (PID 3, delegated KCAP_MINT_GRANT) + seed PM & MM schemas.
    boot_ip_service();

    // 2. service-store (PID 4) & service-blk (PID 5):
    //    按序创建 Suspended 进程锁定 PID 4 与 PID 5，随后先启动 blk 再启动 store。
    let blk_w = mm_alloc(BLK_W_VA_PM);
    unsafe { *BLK_W_HPA.0.get() = blk_w };
    let store_entry = spawn_service_pie("service-store", ST_PID, 0);
    let blk_entry = spawn_service_pie("service-blk", BLK_PID, 0);
    configure_and_start_blk(blk_entry, blk_w, ws);
    configure_and_start_store(store_entry, blk_w);

    // 2.5. Restore persisted S2 SystemPolicy & promote any staged ADR-T8 Next-Boot Blueprint.
    load_persisted_policy();
    apply_staged_boot_blueprint();

    // 3. service-vfs (PID 6) + initialize persistent workspace directories (/data, /safe).
    boot_vfs_service();
    init_workspace_root();

    // 4. service-assembler (PID 7).
    boot_asm_service();

    // 5. Allocate top-level shell session[0] data block + start resident supervised service-net (PID 8).
    let shell_w = mm_alloc(shell_sess_pm_va(0));
    let net_w = mm_alloc(NET_W_VA_PM);
    let net_dma = mm_alloc(NET_DMA_VA_PM);
    unsafe {
        *NET_W_HPA.0.get() = net_w;
        *NET_DMA_HPA.0.get() = net_dma;
    }
    let net_entry = spawn_service_pie("service-net", NET_PID, 0);
    configure_and_start_net(net_entry, net_w, net_dma, shell_w, ws);

    // E3-S4：若当前工作区为原生检疫沙盒（`WS_STATUS_FLAG_QUARANTINE`），绝不启动 `/bin/shell`，
    // 直接进入受双围栏保护的单次候选包受限试跑监督循环。
    let (qerr, qbits) = syscall::workspace(shared::WS_OP_STATUS as usize, ws, 0);
    if qerr == Error::Success && (qbits & shared::WS_STATUS_FLAG_QUARANTINE) != 0 {
        quarantine_worker_loop(ws, shell_w);
    }

    if ws_poweroff_pending() {
        let _ = syscall::unmap_block(NET_PID, NET_SCRATCH_VA);
        let _ = mm_free(shell_w);
        begin_system_poweroff(false);
        return;
    }

    // 6. Boot top-level interactive /bin/shell (slot 0, initial PID 9).
    boot_top_shell(shell_w, true);
}

fn supervised_service_name(pid: usize) -> Option<&'static str> {
    match pid {
        IP_PID => Some("service-ipc-reg"),
        ST_PID => Some("service-store"),
        BLK_PID => Some("service-blk"),
        VFS_PID => Some("service-vfs"),
        ASM_PID => Some("service-assembler"),
        NET_PID => Some("service-net"),
        _ => None,
    }
}

fn query_unified_catalog_pm() -> Option<UnifiedCatalog<'static>> {
    let boot = boot_catalog().filter(|c| c.verify())?;
    let dyn_table = DynPkgTable::query_with(|req| {
        if syscall::ipc_send(ST_PID, req) != Error::Success {
            return None;
        }
        Some(j_wait_msg(|m| {
            m.sender as usize == ST_PID && m.payload[0] == req.payload[0]
        }))
    });
    Some(UnifiedCatalog::new(Some(boot), dyn_table))
}

fn restore_cordis_graph_in_ip() {
    if let Some(catalog) = query_unified_catalog_pm() {
        let mut req = Message::new();
        req.payload[0] = CMD_LOAD_PACKAGES;
        let sel = if syscall::ipc_send(ST_PID, &req) == Error::Success {
            let rep =
                j_wait_msg(|m| m.sender as usize == ST_PID && m.payload[0] == CMD_LOAD_PACKAGES);
            if payload_u32(&rep, 4) == 0 && rep.payload[16] != 0 {
                ActiveSelection::from_u64(payload_u64(&rep, 8))
            } else {
                catalog.initial_selection_for_ws(syscall::my_ws_id())
            }
        } else {
            catalog.initial_selection_for_ws(syscall::my_ws_id())
        };
        unsafe {
            (&mut *MIRRORED_ACTIONS.0.get()).retain_active_packages(sel);
        }
        let mut greq = Message::new();
        greq.payload[0] = CMD_BOOT_GRAPH;
        greq.payload[8..16].copy_from_slice(&sel.to_u64().to_le_bytes());
        if syscall::ipc_send(IP_PID, &greq) == Error::Success {
            let _ = j_wait_msg(|m| m.sender as usize == IP_PID && m.payload[0] == CMD_BOOT_GRAPH);
        }
    }
}

fn replay_mirrored_actions_to_ip() {
    let mut snapshot = [None; MAX_ACTIONS];
    let mut count = 0usize;
    unsafe {
        let view = &*MIRRORED_ACTIONS.0.get();
        while let Some(entry) = view.nth(count) {
            if count >= MAX_ACTIONS {
                break;
            }
            snapshot[count] = Some(entry);
            count += 1;
        }
    }
    for entry in snapshot[..count].iter().flatten() {
        let mutation = match entry.target {
            ActionTarget::TypedRpc { iface, op } => ActionMutation::BindRpc {
                name: entry.name,
                iface,
                op,
            },
            ActionTarget::Package { slot, realm } => ActionMutation::BindPkg {
                name: entry.name,
                slot,
                realm,
            },
        };
        let mut req = Message::new();
        encode_action_mutation(&mut req.payload, CMD_ACTION_SET, &mutation);
        if syscall::ipc_send(IP_PID, &req) == Error::Success {
            let rep =
                j_wait_msg(|m| m.sender as usize == IP_PID && m.payload[0] == CMD_ACTION_SET);
            if payload_u32(&rep, 4) != Error::Success as u32 {
                unsafe {
                    let _ = (&mut *MIRRORED_ACTIONS.0.get()).unbind(&entry.name);
                }
            }
        }
    }
}

fn reseed_ip_after_respawn() {
    let policy = unsafe { (&*POLICY.0.get()).policy };
    if policy.allow_experimental {
        push_ip_experimental(true);
    }
    pm_seed_schema(NAME_STOR, ST_PID, STORE_OPS, true);
    pm_seed_schema(NAME_BLK, BLK_PID, BLK_OPS, true);
    pm_seed_schema(NAME_VFS, VFS_PID, VFS_OPS, true);
    pm_seed_schema(NAME_NET, NET_PID, NET_OPS, true);
    restore_cordis_graph_in_ip();
    replay_mirrored_actions_to_ip();
}

fn handle_mirror_action(sender: usize, msg: &Message) {
    let mut rep = Message::new();
    rep.payload[0] = CMD_MIRROR_ACTION;
    let status = if sender != ASM_PID {
        obs_cap_check(sender, true);
        Error::CapDenied
    } else {
        match decode_action_mutation(&msg.payload, CMD_MIRROR_ACTION)
            .and_then(|m| unsafe { (&mut *MIRRORED_ACTIONS.0.get()).apply_mutation(m) })
        {
            Ok(_) => Error::Success,
            Err(err) => err,
        }
    };
    rep.payload[4..8].copy_from_slice(&(status as u32).to_le_bytes());
    let _ = syscall::ipc_send(sender, &rep);
}

fn handle_drop_caches(sender: usize) {
    let mut rep = Message::new();
    rep.payload[0] = CMD_DROP_CACHES;
    let allowed = (is_free_command(sender) || is_caps_command(sender) || is_shell_session(sender))
        && caller_in_top_level_session(sender);
    if !allowed {
        obs_cap_check(sender, true);
        rep.payload[4..8].copy_from_slice(&(Error::CapDenied as u32).to_le_bytes());
        let _ = syscall::ipc_send(sender, &rep);
        return;
    }
    let mut req = Message::new();
    req.payload[0] = CMD_MM_CACHE;
    req.payload[1] = CACHE_OP_DROP;
    req.payload[2] = CACHE_DROP_ALL;
    let serr = syscall::ipc_send(MM_PID, &req);
    if serr != Error::Success {
        rep.payload[4..8].copy_from_slice(&(serr as u32).to_le_bytes());
        let _ = syscall::ipc_send(sender, &rep);
        return;
    }
    let mm_rep = j_wait_msg(|m| m.sender as usize == MM_PID && m.payload[0] == CMD_MM_CACHE);
    rep.payload[4..8].copy_from_slice(&mm_rep.payload[4..8]);
    rep.payload[8..16].copy_from_slice(&mm_rep.payload[8..16]);
    let _ = syscall::ipc_send(sender, &rep);
}

/// 清零共享 DMA 块前先复位 VirtIO legacy MMIO 设备、确认残留中断线并解绑 QueuePFN，杜绝宿主设备悬空游标越界读零描述符。
fn quiesce_virtio_mmio(mmio_gpa: usize, queue_count: u32) {
    const REG_QUEUE_SEL: usize = 0x030;
    const REG_QUEUE_PFN: usize = 0x040;
    const REG_INTERRUPT_STATUS: usize = 0x060;
    const REG_INTERRUPT_ACK: usize = 0x064;
    const REG_STATUS: usize = 0x070;
    if syscall::map_page(PM_PID, PAGE_SCRATCH_VA_PM, mmio_gpa, PAGE_PERM_RW) == Error::Success {
        unsafe {
            core::ptr::write_volatile((PAGE_SCRATCH_VA_PM + REG_STATUS) as *mut u32, 0);
            let st =
                core::ptr::read_volatile((PAGE_SCRATCH_VA_PM + REG_INTERRUPT_STATUS) as *const u32);
            if st != 0 {
                core::ptr::write_volatile((PAGE_SCRATCH_VA_PM + REG_INTERRUPT_ACK) as *mut u32, st);
            }
            for q in 0..queue_count {
                core::ptr::write_volatile((PAGE_SCRATCH_VA_PM + REG_QUEUE_SEL) as *mut u32, q);
                core::ptr::write_volatile((PAGE_SCRATCH_VA_PM + REG_QUEUE_PFN) as *mut u32, 0);
            }
            #[cfg(target_arch = "riscv64")]
            core::arch::asm!("fence rw, io", options(nostack));
        }
        let _ = syscall::unmap_page(PM_PID, PAGE_SCRATCH_VA_PM);
    }
}

fn respawn_supervised_service(dying: usize, svc_name: &'static str, cause: u32) {
    audit_str("[service-pm][supervise] service pid ");
    audit_dec(dying);
    audit_str(" (");
    audit_str(svc_name);
    audit_str(") terminated unexpectedly (cause=");
    audit_str(if cause == 0 { "Exit" } else { "Fault" });
    audit_str(") — reclaiming & respawning\n");

    if dying != IP_PID {
        let (_ec, dep_count, deps) = dereg_entries(dying);
        for &dep in &deps[..dep_count] {
            notify_withdraw(dying, dep);
        }
    }
    let _ = reclaim_blocks(dying);
    unsafe {
        let _ = (*SNAPSHOTS.0.get()).clear(dying);
    }
    cap_revoke_impl(dying as u32, u32::MAX);
    obs_reset(dying);

    let ws = current_ws_id();
    match dying {
        IP_PID => {
            boot_ip_service();
            reseed_ip_after_respawn();
        }
        BLK_PID => {
            if let Ok(assign) = syscall::dev_info_ws_assign(ws) {
                for idx in [assign.fat_blk_idx, assign.cas_blk_idx] {
                    if idx != shared::dev_info::DEV_IDX_NONE {
                        if let Ok(dev) = syscall::dev_info_entry(idx as usize) {
                            quiesce_virtio_mmio(dev.mmio_base as usize, 1);
                        }
                    }
                }
            } else if let Some(pair) = shared::virt_mmio::BLOCK.get(ws) {
                for &mmio_gpa in pair {
                    quiesce_virtio_mmio(mmio_gpa, 1);
                }
            }
            let blk_w = unsafe { *BLK_W_HPA.0.get() };
            unsafe { core::ptr::write_bytes(BLK_W_VA_PM as *mut u8, 0, MEGAPAGE) };
            let entry = spawn_service_pie("service-blk", BLK_PID, 0);
            configure_and_start_blk(entry, blk_w, ws);
            restore_cordis_graph_in_ip();
        }
        ST_PID => {
            let blk_w = unsafe { *BLK_W_HPA.0.get() };
            let entry = spawn_service_pie("service-store", ST_PID, 0);
            configure_and_start_store(entry, blk_w);
            restore_cordis_graph_in_ip();
        }
        VFS_PID => {
            audit_str(
                "[service-pm][supervise] service-vfs remounting committed Lore tip (uncommitted overlay/tmpfs discarded)\n",
            );
            boot_vfs_service();
            restore_cordis_graph_in_ip();
        }
        ASM_PID => {
            boot_asm_service();
        }
        NET_PID => {
            if let Ok(assign) = syscall::dev_info_ws_assign(ws) {
                if assign.net_idx != shared::dev_info::DEV_IDX_NONE {
                    if let Ok(dev) = syscall::dev_info_entry(assign.net_idx as usize) {
                        quiesce_virtio_mmio(dev.mmio_base as usize, 2);
                    }
                }
            } else if ws == 0 {
                quiesce_virtio_mmio(shared::virt_mmio::NET, 2);
            }
            let net_w = unsafe { *NET_W_HPA.0.get() };
            let net_dma = unsafe { *NET_DMA_HPA.0.get() };
            let shell_w = unsafe { (&*SESSIONS.0.get())[0].w_hpa };
            unsafe {
                core::ptr::write_bytes(NET_W_VA_PM as *mut u8, 0, MEGAPAGE);
                core::ptr::write_bytes(NET_DMA_VA_PM as *mut u8, 0, MEGAPAGE);
            }
            let entry = spawn_service_pie("service-net", NET_PID, 0);
            configure_and_start_net(entry, net_w, net_dma, shell_w, ws);
            restore_cordis_graph_in_ip();
        }
        _ => unreachable!(),
    }

    let count = unsafe {
        let slot = &mut (*RESPAWN_COUNTS.0.get())[dying];
        *slot = slot.saturating_add(1);
        *slot
    };
    audit_str("[service-pm][supervise] service pid ");
    audit_dec(dying);
    audit_str(" (");
    audit_str(svc_name);
    audit_str(") recovered (respawn #");
    audit_dec(count as usize);
    audit_str(")\n");
}

fn handle_supervise_fault(sender: usize, msg: &Message) {
    let mut rep = Message::new();
    rep.payload[0] = CMD_SUPERVISE_FAULT;
    if (!is_shell_session(sender) && !is_caps_command(sender))
        || !caller_in_top_level_session(sender)
    {
        obs_cap_check(sender, true);
        rep.payload[4..8].copy_from_slice(&(Error::CapDenied as u32).to_le_bytes());
        let _ = syscall::ipc_send(sender, &rep);
        return;
    }
    let target_pid = msg.payload[1] as usize;
    if supervised_service_name(target_pid).is_none() {
        rep.payload[4..8].copy_from_slice(&(Error::InvalidArg as u32).to_le_bytes());
        let _ = syscall::ipc_send(sender, &rep);
        return;
    }

    let (merr, stale_h) = syscall::handle_mint(target_pid, HANDLE_RIGHT_SEND);
    if merr != Error::Success {
        rep.payload[4..8].copy_from_slice(&(merr as u32).to_le_bytes());
        let _ = syscall::ipc_send(sender, &rep);
        return;
    }

    let mut trig = Message::new();
    trig.payload[0] = CMD_INJECT_FAULT;
    let serr = syscall::ipc_send(target_pid, &trig);
    if serr != Error::Success {
        let _ = syscall::handle_drop(stale_h);
        rep.payload[4..8].copy_from_slice(&(serr as u32).to_le_bytes());
        let _ = syscall::ipc_send(sender, &rep);
        return;
    }

    let death = j_wait_msg(|m| {
        m.sender as usize == target_pid && m.payload[0..4] == MAGIC_DEATH.to_le_bytes()
    });
    handle_death_record(&death);

    let aba_err = syscall::handle_send(stale_h, core::ptr::null());
    let _ = syscall::handle_drop(stale_h);
    let aba_ok = u32::from(aba_err == Error::InvalidPid);
    let count = unsafe { (*RESPAWN_COUNTS.0.get())[target_pid] };
    let status = if aba_ok == 1 {
        Error::Success
    } else {
        Error::InvalidArg
    };
    rep.payload[4..8].copy_from_slice(&(status as u32).to_le_bytes());
    rep.payload[8..12].copy_from_slice(&count.to_le_bytes());
    rep.payload[12..16].copy_from_slice(&aba_ok.to_le_bytes());
    let _ = syscall::ipc_send(sender, &rep);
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
    assert!(
        cap_grant_impl(PM_PID, CAP_FS_READ, FS_GRANT_DEADLINE)
            && cap_grant_impl(PM_PID, CAP_FS_WRITE, FS_GRANT_DEADLINE),
        "workspace root access grant failed"
    );
    let hpa = mm_alloc(ROOT_INIT_VA_PM);
    let mut changed = false;
    for dir in ["/data", "/safe"] {
        match fs_req(ROOT_INIT_VA_PM, hpa, CMD_MKDIR, dir, 0).0 {
            0 => changed = true,
            ERR_EXISTS => {}
            _ => panic!("cannot initialize workspace root dir"),
        }
    }
    if changed {
        assert!(
            fs_req(ROOT_INIT_VA_PM, hpa, CMD_COMMIT_OVERLAY, "/", 0).0 == 0,
            "workspace root commit failed"
        );
    }
    assert!(mm_free(hpa), "workspace root block free failed");
}

fn boot_top_shell(shell_w: usize, first_boot: bool) {
    if !first_boot {
        unsafe {
            core::ptr::write_bytes(shell_sess_pm_va(0) as *mut u8, 0, MEGAPAGE);
        }
    }
    // 直接从只读共享 `system_image`（0x8902_0000）解析 `/bin/shell` ELF，
    // 绕过 VFS 48 KiB 缓冲上限且零多余拷贝，支持最高 96 KiB Shell 镜像。
    let elf_bytes = sos_services::system_image::boot_image()
        .and_then(|img| img.find("shell"))
        .expect("boot_top_shell missing /bin/shell in system_image");
    let pie_base = next_pie_load_base(u64::from(TAG_SHELL) ^ (shell_w as u64));
    let plan = ElfPlan::parse(elf_bytes, pie_base)
        .unwrap_or_else(|_| panic!("boot_top_shell invalid ELF"));
    assert!(
        !plan.pages().iter().any(|p| {
            p.va == startup::NATIVE_VA
                || (USER_STACK_GUARD_VA..USER_STACK_TOP_VA).contains(&p.va)
                || (SHELL_W_VA..SHELL_W_VA + MEGAPAGE).contains(&p.va)
        }),
        "boot_top_shell ELF page overlaps reserved VA"
    );

    let (cerr, pid) = syscall::process_create(0, 0, plan.entry_va);
    if cerr != Error::Success || (first_boot && pid != SHELL_PID) || pid <= NET_PID {
        panic!("boot_top_shell process_create mismatch");
    }
    assert_ok(
        mm_commit_set(pid, ELASTIC_STACK_RESERVE_PAGES),
        "boot_top_shell elastic stack commit",
    );

    // 映射全部 4KiB W^X ELF 段页（R|X 代码、R 只读数据、R|W 数据/.bss）。
    let mut page_buf = [0u8; ELF_PAGE_SIZE];
    for spec in plan.pages() {
        if plan.fill_page(elf_bytes, spec.va, &mut page_buf).is_err() {
            panic!("boot_top_shell fill_page failed");
        }
        let page_gpa = mm_alloc_page(pid, spec.va, PAGE_SCRATCH_VA_PM)
            .expect("boot_top_shell alloc elf page failed");
        unsafe {
            core::ptr::copy_nonoverlapping(
                page_buf.as_ptr(),
                PAGE_SCRATCH_VA_PM as *mut u8,
                ELF_PAGE_SIZE,
            );
        }
        let _ = syscall::unmap_page(PM_PID, PAGE_SCRATCH_VA_PM);
        assert_ok(
            syscall::map_page(pid, spec.va, page_gpa, spec.perm),
            "boot_top_shell map elf page",
        );
    }

    // K2 弹性用户栈：初始仅映射顶部 2 × 4KiB（8KiB：`0x402F_E000..0x4030_0000`），
    // 按需向下扩容至 `0x402F_0000`（64KiB），`0x402E_F000` 保持永久未映射作为硬件 Guard Page。
    for i in 0..INITIAL_STACK_PAGES {
        let sva = STACK_BOTTOM_VA + i * ELF_PAGE_SIZE;
        let sgpa = mm_alloc_page(pid, sva, 0).expect("boot_top_shell alloc stack page failed");
        assert_ok(
            syscall::map_page(pid, sva, sgpa, PAGE_PERM_RW),
            "boot_top_shell map stack page",
        );
    }

    // 分配 1 × 4KiB 只读启动页（startup::NATIVE_VA），写入空 Startup 快照。
    let argv_gpa = mm_alloc_page(pid, startup::NATIVE_VA, PAGE_SCRATCH_VA_PM)
        .expect("boot_top_shell alloc startup page failed");
    let empty_startup = Startup {
        argv: &[],
        env: &[],
        flags: 0,
        stdin_len: 0,
        stdin_pipe: 0,
        stdout_pipe: 0,
        package: None,
    };
    empty_startup.write_to(PAGE_SCRATCH_VA_PM);
    vwrite32(PAGE_SCRATCH_VA_PM + stdout::STARTUP_FLAGS_OFF, 0);
    vwrite32(PAGE_SCRATCH_VA_PM + stdin::STARTUP_LEN_OFF, 0);
    vwrite32(PAGE_SCRATCH_VA_PM + startup::STDIN_PIPE_OFF, 0);
    vwrite32(PAGE_SCRATCH_VA_PM + startup::STDOUT_PIPE_OFF, 0);
    let _ = syscall::unmap_page(PM_PID, PAGE_SCRATCH_VA_PM);
    assert_ok(
        syscall::map_page(pid, startup::NATIVE_VA, argv_gpa, PAGE_PERM_R),
        "boot_top_shell map startup page",
    );

    assert_ok(
        syscall::map_block(pid, SHELL_W_VA, shell_w, PERM_RW),
        "shell data block map",
    );
    mm_bind_lease(shell_w, pid, SHELL_W_VA);

    cap_snapshot_record(pid);
    obs_init_pie_at(
        pid,
        plan.pages().len() + INITIAL_STACK_PAGES + 1,
        pie_base,
        aslr_entropy_code(),
    );
    obs_set_tag(pid, TAG_SHELL);

    if !cap_grant_impl(pid, CAP_FS_READ, FS_GRANT_DEADLINE)
        || !cap_grant_impl(pid, CAP_FS_WRITE, FS_GRANT_DEADLINE)
        || !cap_grant_impl(PM_PID, CAP_FS_READ, FS_GRANT_DEADLINE)
    {
        panic!("boot_top_shell FS grant failed");
    }
    if pid != SHELL_PID {
        let _ = syscall::proc_attention(pid, (WEIGHT_PROC_FG - 1) as usize);
    }
    unsafe {
        (*SESSIONS.0.get())[0] = ShellSession {
            active: true,
            initialized: false,
            is_top_level: true,
            pid,
            w_hpa: shell_w,
            ..ShellSession::EMPTY
        };
        *TOP_SHELL_FIRST_BOOT_PENDING.0.get() = u32::from(first_boot);
    }
    assert_ok(syscall::watch(pid, WATCH_OP_REGISTER as usize), "shell watch");
    assert_ok(
        syscall::process_start(pid, plan.entry_va, STACK_TOP_VA),
        "shell start",
    );
}

fn send_shell_init_reply(sender: usize, err: Error, w_hpa: usize, flags: u32) {
    let mut rep = Message::new();
    rep.payload[0] = CMD_SHELL_INIT;
    rep.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    rep.payload[8..16].copy_from_slice(&(w_hpa as u64).to_le_bytes());
    rep.payload[16..20].copy_from_slice(&flags.to_le_bytes());
    let _ = syscall::ipc_send(sender, &rep);
}

/// ADR-T6 `/bin/shell` 会话注册与 2MiB 工作块协商（`CMD_SHELL_INIT`）：
/// - 顶层会话（槽位 0）返回预映射 `w_hpa` 与 `TOP_LEVEL | FIRST_BOOT` 标志；
/// - 嵌套子 Shell 动态分配槽位 `1..3` 与独立 2MiB 工作块，映射至 `SHELL_W_VA`，继承父会话初始 `cwd` 与 FS 授权。
fn handle_shell_init(sender: usize) {
    if !is_cmd_tag(sender, TAG_SHELL) {
        obs_cap_check(sender, true);
        send_shell_init_reply(sender, Error::CapDenied, 0, 0);
        return;
    }
    if let Some(si) = session_idx_by_pid(sender) {
        let (w_hpa, is_top) = unsafe {
            let s = &mut (*SESSIONS.0.get())[si];
            s.initialized = true;
            (s.w_hpa, s.is_top_level)
        };
        let mut flags = 0u32;
        if is_top {
            flags |= SHELL_INIT_FLAG_TOP_LEVEL;
            if unsafe { *TOP_SHELL_FIRST_BOOT_PENDING.0.get() } != 0 {
                unsafe { *TOP_SHELL_FIRST_BOOT_PENDING.0.get() = 0 };
                flags |= SHELL_INIT_FLAG_FIRST_BOOT;
            }
        }
        send_shell_init_reply(sender, Error::Success, w_hpa, flags);
        return;
    }

    let slot_idx = unsafe {
        (1..MAX_SHELL_SESSIONS).find(|&i| !(&*SESSIONS.0.get())[i].active)
    };
    let Some(slot_idx) = slot_idx else {
        send_shell_init_reply(sender, Error::NoFreeSlot, 0, 0);
        return;
    };

    let pm_va = shell_sess_pm_va(slot_idx);
    let w_hpa = match try_mm_alloc(pm_va) {
        Ok(hpa) => hpa,
        Err(err) => {
            send_shell_init_reply(sender, err, 0, 0);
            return;
        }
    };
    let merr = syscall::map_block(sender, SHELL_W_VA, w_hpa, PERM_RW);
    if merr != Error::Success {
        let _ = mm_free(w_hpa);
        send_shell_init_reply(sender, merr, 0, 0);
        return;
    }
    mm_bind_lease(w_hpa, sender, SHELL_W_VA);

    // ADR-T5：嵌套子 Shell 已在 `create_app` 时经 `GrantTable::inherit_to_child` 按单调深度递减
    // 继承父会话作用域化授权（不在此处重新放大为全局 `GrantScope::Any`），仅复制初始 `cwd`。
    let parent_shell_pid = resolve_caller_shell_pid(sender);
    if let Some(psi) = session_idx_by_pid(parent_shell_pid) {
        let parent_va = shell_sess_pm_va(psi);
        unsafe {
            core::ptr::copy_nonoverlapping(
                (parent_va + SHELL_CWD_OFF) as *const u8,
                (pm_va + SHELL_CWD_OFF) as *mut u8,
                SHELL_CWD_SLOT_SIZE,
            );
        }
    }

    let is_bg_job = unsafe {
        (&*JOBS.0.get())
            .iter()
            .any(|j| j.used && j.pid == sender && j.is_bg)
    };
    if !is_bg_job {
        let _ = syscall::proc_attention(sender, WEIGHT_SUBSHELL);
    }

    unsafe {
        (*SESSIONS.0.get())[slot_idx] = ShellSession {
            active: true,
            initialized: true,
            is_top_level: false,
            pid: sender,
            w_hpa,
            ..ShellSession::EMPTY
        };
    }
    send_shell_init_reply(sender, Error::Success, w_hpa, 0);
}

#[inline]
fn ws_poweroff_pending() -> bool {
    let (err, data) = syscall::workspace(shared::WS_OP_SELF as usize, 0, 0);
    err == Error::Success && (data & shared::WS_SELF_FLAG_POWEROFF) != 0
}



/// ADR-T6 独立显式系统关机编排（`CMD_SYSTEM_SHUTDOWN`，仅限封存 `/bin/shutdown` 或顶层活跃 `ShellSession`）：
/// 先通知 Hypervisor 启动全机多 Workspace 并发优雅排空，再中止并回收本工作区全部用户进程与会话块，
/// 随后驱动常驻服务按 `net -> vfs -> asm -> store -> blk -> ipc-reg -> mm -> pm` 逆依赖顺序刷盘静默下线。
fn handle_system_shutdown(sender: usize) {
    if (!is_shutdown_command(sender) && !is_shell_session(sender))
        || !caller_in_top_level_session(sender)
    {
        obs_cap_check(sender, true);
        let mut rep = Message::new();
        rep.payload[0] = CMD_SYSTEM_SHUTDOWN;
        rep.payload[4..8].copy_from_slice(&(Error::CapDenied as u32).to_le_bytes());
        let _ = syscall::ipc_send(sender, &rep);
        return;
    }
    begin_system_poweroff(true);
}

fn begin_system_poweroff(initiate_global: bool) {
    if unsafe { *SYSTEM_SHUTTING_DOWN.0.get() != 0 || *SHUTDOWN_STEP.0.get() != 0 } {
        return;
    }
    unsafe { *SYSTEM_SHUTTING_DOWN.0.get() = 1 };
    if initiate_global || !ws_poweroff_pending() {
        let _ = syscall::workspace(
            shared::WS_OP_DESTROY as usize,
            shared::WS_DESTROY_POWEROFF_ALL,
            0,
        );
    }
    audit_str("[service-pm] system shutdown requested — draining user sessions & cascading services\n");

    abort_pipe_staging();
    unsafe {
        *JOBS.0.get() = [JobEntry::EMPTY; MAX_JOBS];
        *NEXT_JOB_ID.0.get() = 1;
    }

    let _ = syscall::unmap_block(NET_PID, NET_SCRATCH_VA);

    for pid in (NET_PID + 1)..MAX_PROCS {
        if syscall::proc_attention(pid, 0).0 == Error::Success {
            let _ = syscall::watch(pid, WATCH_OP_CLEAR as usize);
            if syscall::process_abort(pid) == Error::Success {
                release_process_resources(pid);
            }
        }
    }

    for idx in 0..MAX_SHELL_SESSIONS {
        let s = unsafe {
            core::mem::replace(&mut (*SESSIONS.0.get())[idx], ShellSession::EMPTY)
        };
        if s.j_app_reply_slot != NO_REPLY_SLOT {
            let _ = syscall::handle_drop(s.j_app_reply_slot);
        }
        if s.j_app_hpa != 0 {
            let _ = mm_free(s.j_app_hpa);
        }
        if !s.fg_native && s.fg_img_hpa != 0 {
            let _ = mm_free(s.fg_img_hpa);
        }
        if s.fg_w_hpa != 0 {
            let _ = mm_free(s.fg_w_hpa);
        }
        if s.w_hpa != 0 {
            let _ = mm_free(s.w_hpa);
        }
    }

    cascade_send(CMD_NET_SHUTDOWN, NET_PID, 1);
}

// ---------------------------------------------------------------------------
// 进程退出协议、死亡失效与有序关机级联
// ---------------------------------------------------------------------------

fn handle_exit_request(sender: usize, msg: &Message) {
    if is_shell_session(sender) {
        grant_exit(sender);
        return;
    }
    let native = obs_is_pie(sender)
        || session_idx_by_fg_pid(sender)
            .map(|si| unsafe { (&*SESSIONS.0.get())[si].fg_native })
            .unwrap_or(false)
        || session_idx_by_j_app_pid(sender)
            .map(|si| unsafe { (&*SESSIONS.0.get())[si].j_app_name == APP_PATH })
            .unwrap_or(false);
    if native {
        // 4KiB W^X PIE 进程（包括有序关机级联中的系统服务 2..=8）代码/栈页与存活进程绑定，
        // 先批准其执行 process_exit()，在收到 MAGIC_DEATH 后再由 PM 安全回收页并推进下一关机级。
        grant_exit(sender);
        return;
    }
    note_exec_status(sender, payload_u32(msg, 4));
    exit_protocol_steps(sender);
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
    cap_scrub_process_with_vfs_notify(sender, true);
    obs_reset(sender);
}

fn exit_protocol_steps(sender: usize) {
    release_process_resources(sender);
    if let Some(si) = session_idx_by_j_app_pid(sender) {
        j_app_freed(si, 0);
    }
    if let Some(si) = session_idx_by_fg_pid(sender) {
        exec_freed(si);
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

fn in_page_fault() -> bool {
    unsafe { *IN_PAGE_FAULT.0.get() != 0 }
}

fn is_kernel_page_fault(msg: &Message) -> bool {
    msg.sender == 0 && msg.payload[0..4] == MAGIC_PAGE_FAULT.to_le_bytes()
}

fn service_page_fault(msg: &Message) {
    unsafe { *IN_PAGE_FAULT.0.get() = 1 };
    handle_page_fault(msg);
    unsafe { *IN_PAGE_FAULT.0.get() = 0 };
}

/// K2 × ADR-T10 用户态主线程/子线程弹性栈按需缺页处理器（仅响应微内核 `sender == 0` 的 `MAGIC_PAGE_FAULT` 上调）。
fn handle_page_fault(msg: &Message) {
    let fault_pid = payload_u32(msg, 4) as usize;
    let fault_tid = payload_u32(msg, 12) as usize;
    let reply_target = fault_pid | (fault_tid << 16);
    let stval = payload_u64(msg, 16) as usize;
    if fault_pid == 0 || fault_pid >= MAX_PROCS || fault_tid >= shared::MAX_THREADS {
        return;
    }
    if fault_pid == MM_PID {
        let _ = syscall::fault_reply(reply_target, FAULT_ACTION_KILL as usize);
        return;
    }
    let page_va = stval & !(ELF_PAGE_SIZE - 1);
    let (is_pie, mapped_pages) = unsafe {
        let o = (*OBS.0.get())[fault_pid];
        (o.is_pie, o.mapped_pages as usize)
    };
    let is_main_stack = (USER_STACK_ELASTIC_MIN_VA..USER_STACK_TOP_VA).contains(&page_va);
    let is_child_stack = matches!(shared::thread_stack_slot_of_va(page_va), Some((_, false)));
    if !is_pie
        || (!is_main_stack && !is_child_stack)
        || (is_main_stack && mapped_pages >= MAX_MAPPED_PAGES)
    {
        let _ = syscall::fault_reply(reply_target, FAULT_ACTION_KILL as usize);
        return;
    }
    let Some(page_gpa) =
        mm_alloc_page_with_flags(fault_pid, page_va, 0, ALLOC_PAGE_CONSUME_COMMIT)
    else {
        let _ = syscall::fault_reply(reply_target, FAULT_ACTION_KILL as usize);
        return;
    };
    if syscall::map_page(fault_pid, page_va, page_gpa, PAGE_PERM_RW) != Error::Success {
        let _ = mm_free_page(page_gpa);
        let _ = syscall::fault_reply(reply_target, FAULT_ACTION_KILL as usize);
        return;
    }
    unsafe {
        let o = &mut (*OBS.0.get())[fault_pid];
        if is_main_stack {
            o.mapped_pages = o.mapped_pages.saturating_add(1);
        }
        o.stack_grows = o.stack_grows.saturating_add(1);
    }
    let _ = syscall::fault_reply(reply_target, FAULT_ACTION_RESUME as usize);
}

/// 判断指定 `ShellSession` 是否正等待某个嵌套子 `ShellSession`（用于将 `Ctrl-C` 精准路由至最内层叶子前台任务）。
fn session_waits_on_child_shell(si: usize) -> bool {
    let s = unsafe { (&*SESSIONS.0.get())[si] };
    if !s.active {
        return false;
    }
    if s.fg_pid != 0 && is_shell_session(s.fg_pid) {
        return true;
    }
    if s.j_app_pid != 0 && is_shell_session(s.j_app_pid) {
        return true;
    }
    if s.active_pipeline.active {
        for k in 0..s.active_pipeline.count {
            if s.active_pipeline.alive[k] && is_shell_session(s.active_pipeline.pids[k]) {
                return true;
            }
        }
    }
    unsafe {
        (&*JOBS.0.get()).iter().any(|j| {
            j.used
                && j.owner_shell_pid == s.pid
                && j.waiting_fg_reply
                && j.state == JOB_STATE_RUNNING
                && is_shell_session(j.pid)
        })
    }
}

fn session_has_fg_work(si: usize) -> bool {
    let s = unsafe { (&*SESSIONS.0.get())[si] };
    if !s.active {
        return false;
    }
    if s.active_pipeline.active || s.j_app_pid != 0 || s.fg_pid != 0 {
        return true;
    }
    unsafe {
        (&*JOBS.0.get()).iter().any(|j| {
            j.used
                && j.owner_shell_pid == s.pid
                && j.waiting_fg_reply
                && j.state == JOB_STATE_RUNNING
        })
    }
}

/// 处理微内核合成的前台 `Ctrl-C` (`0x03`) 中断：
/// 定位最内层拥有非子 Shell 叶子前台任务的 `ShellSession`，按优先级中止其活跃并发管道、`fg` 作业或单前台子进程，
/// 零泄漏回收全部页/块与能力，并以退出码 `130` 唤醒该层 `/bin/shell` 或 `/bin/run`（外层父 Shell 与后台 `&` 作业不受影响）。
fn handle_interrupt() {
    if ws_poweroff_pending() {
        begin_system_poweroff(false);
        return;
    }
    let target_si = (0..MAX_SHELL_SESSIONS)
        .rev()
        .find(|&si| session_has_fg_work(si) && !session_waits_on_child_shell(si))
        .or_else(|| {
            (0..MAX_SHELL_SESSIONS)
                .rev()
                .find(|&si| session_has_fg_work(si))
        });
    let Some(si) = target_si else {
        return;
    };
    let shell_pid = unsafe { (&*SESSIONS.0.get())[si].pid };

    // 1. 若该会话存在活跃的前台并发内核管道，一次性中止全部存活阶段并回复 CMD_PIPE_GO。
    let pipe_active = unsafe { (&*SESSIONS.0.get())[si].active_pipeline.active };
    if pipe_active {
        putstr("^C\n");
        let (count, pids, alive, last_pid) = unsafe {
            let p = &mut (*SESSIONS.0.get())[si].active_pipeline;
            p.active = false;
            (p.count, p.pids, p.alive, p.last_pid)
        };
        for i in 0..count {
            if alive[i] && pids[i] != 0 {
                abort_descendant_process(pids[i]);
            }
        }
        publish_last_status(si, EXIT_STATUS_SIGINT);
        let _ = syscall::ipc_send(
            shell_pid,
            &launch_result(CMD_PIPE_GO, Error::Success, last_pid, EXIT_STATUS_SIGINT),
        );
        return;
    }

    // 2. 若该会话存在经 `fg` 提至前台的作业，仅中止该前台作业并回复 CMD_WAIT_JOB。
    let fg_job = unsafe {
        let jobs = &mut *JOBS.0.get();
        jobs.iter_mut()
            .find(|j| {
                j.used
                    && j.owner_shell_pid == shell_pid
                    && j.waiting_fg_reply
                    && j.state == JOB_STATE_RUNNING
            })
            .map(|j| {
                let info = (j.pid, j.job_id);
                *j = JobEntry::EMPTY;
                info
            })
    };
    if let Some((pid, job_id)) = fg_job {
        putstr("^C\n");
        abort_descendant_process(pid);
        maybe_reset_job_counter();
        publish_last_status(si, EXIT_STATUS_SIGINT);
        send_wait_job_reply(shell_pid, Error::Success, pid, job_id, EXIT_STATUS_SIGINT);
        return;
    }

    // 3. 常规前台子进程（`CMD_RUN` / `CMD_EXEC`）。
    let (j_app, e_pid, reply_slot) = unsafe {
        let s = &(&*SESSIONS.0.get())[si];
        (s.j_app_pid, s.fg_pid, s.j_app_reply_slot)
    };
    let target = if j_app != 0 { j_app } else { e_pid };
    if target == 0 || is_shell_session(target) {
        return;
    }
    putstr("^C\n");
    abort_descendant_process(target);
    if target == j_app {
        if reply_slot == NO_REPLY_SLOT {
            publish_last_status(si, EXIT_STATUS_SIGINT);
        }
        j_app_freed(si, EXIT_STATUS_SIGINT);
    } else if target == e_pid {
        publish_last_status(si, EXIT_STATUS_SIGINT);
        exec_freed(si);
    }
}

/// 递归中止一个用户后代进程（若其自身也是一个嵌套 `ShellSession`，一并递归清理其子进程并释放其 2MiB `w_hpa`）。
fn abort_descendant_process(pid: usize) {
    if pid <= NET_PID || pid >= MAX_PROCS {
        return;
    }
    if let Some(child_si) = session_idx_by_pid(pid) {
        teardown_shell_session_children(child_si);
        let cs = unsafe {
            core::mem::replace(&mut (*SESSIONS.0.get())[child_si], ShellSession::EMPTY)
        };
        if !cs.is_top_level && cs.w_hpa != 0 {
            let _ = mm_free(cs.w_hpa);
        }
    }
    let _ = syscall::watch(pid, WATCH_OP_CLEAR as usize);
    if syscall::process_abort(pid) == Error::Success {
        release_process_resources(pid);
    }
}

/// 清理指定 `ShellSession` 名下全部在途管道装配、并发管道阶段、前台命令与后台 `&` 作业。
fn teardown_shell_session_children(si: usize) {
    let s_snap = unsafe { (&*SESSIONS.0.get())[si] };
    if !s_snap.active {
        return;
    }
    let owner_pid = s_snap.pid;
    abort_pipe_staging_for(owner_pid);

    if s_snap.active_pipeline.active {
        unsafe {
            (*SESSIONS.0.get())[si].active_pipeline = ActivePipeline::EMPTY;
        }
        for k in 0..s_snap.active_pipeline.count {
            if s_snap.active_pipeline.alive[k] && s_snap.active_pipeline.pids[k] != 0 {
                abort_descendant_process(s_snap.active_pipeline.pids[k]);
            }
        }
    }

    if s_snap.j_app_pid != 0 {
        unsafe {
            let s = &mut (*SESSIONS.0.get())[si];
            s.j_app_pid = 0;
            s.j_app_hpa = 0;
            s.j_app_name = 0;
            s.j_app_reply_slot = NO_REPLY_SLOT;
        }
        if s_snap.j_app_reply_slot != NO_REPLY_SLOT {
            let _ = syscall::handle_drop(s_snap.j_app_reply_slot);
        }
        abort_descendant_process(s_snap.j_app_pid);
        if s_snap.j_app_hpa != 0 {
            let _ = mm_free(s_snap.j_app_hpa);
        }
    }

    if s_snap.fg_pid != 0 {
        unsafe {
            let s = &mut (*SESSIONS.0.get())[si];
            s.fg_pid = 0;
            s.fg_img_hpa = 0;
            s.fg_w_hpa = 0;
            s.fg_name = 0;
            s.fg_native = false;
            s.fg_flags = 0;
            s.fg_stdin_len = 0;
            s.fg_env_off = 0;
            s.fg_env_len = 0;
        }
        abort_descendant_process(s_snap.fg_pid);
        if !s_snap.fg_native && s_snap.fg_img_hpa != 0 {
            let _ = mm_free(s_snap.fg_img_hpa);
        }
        if s_snap.fg_w_hpa != 0 {
            let _ = mm_free(s_snap.fg_w_hpa);
        }
    }

    let mut orphan_pids = [0usize; MAX_JOBS];
    let mut orphan_count = 0usize;
    unsafe {
        for j in (&mut *JOBS.0.get()).iter_mut() {
            if j.used && j.owner_shell_pid == owner_pid {
                if j.state == JOB_STATE_RUNNING && j.pid != 0 {
                    orphan_pids[orphan_count] = j.pid;
                    orphan_count += 1;
                }
                *j = JobEntry::EMPTY;
            }
        }
    }
    for &opid in &orphan_pids[..orphan_count] {
        abort_descendant_process(opid);
    }
    maybe_reset_job_counter();
}

fn handle_shutdown_death(step: u32, dying: usize) -> bool {
    if step == 0 {
        return false;
    }
    match (step, dying) {
        (1, NET_PID) => {
            let _ = dereg_entries(NET_PID);
            let _ = reclaim_blocks(NET_PID);
            obs_reset(NET_PID);
            let nw = unsafe { *NET_W_HPA.0.get() };
            if nw != 0 {
                let _ = mm_free(nw);
                unsafe { *NET_W_HPA.0.get() = 0 };
            }
            let nd = unsafe { *NET_DMA_HPA.0.get() };
            if nd != 0 {
                let _ = mm_free(nd);
                unsafe { *NET_DMA_HPA.0.get() = 0 };
            }
            cascade_send(CMD_VFS_SHUTDOWN, VFS_PID, 2);
            true
        }
        (2, VFS_PID) => {
            let _ = dereg_entries(VFS_PID);
            let _ = reclaim_blocks(VFS_PID);
            obs_reset(VFS_PID);
            cascade_send(CMD_ST_SHUTDOWN, ASM_PID, 3);
            true
        }
        (3, ASM_PID) => {
            let _ = dereg_entries(ASM_PID);
            let _ = reclaim_blocks(ASM_PID);
            obs_reset(ASM_PID);
            cascade_send(CMD_ST_SHUTDOWN, ST_PID, 4);
            true
        }
        (4, ST_PID) => {
            let _ = dereg_entries(ST_PID);
            let _ = reclaim_blocks(ST_PID);
            obs_reset(ST_PID);
            cascade_send(CMD_BLK_SHUTDOWN, BLK_PID, 5);
            true
        }
        (5, BLK_PID) => {
            let _ = dereg_entries(BLK_PID);
            let _ = reclaim_blocks(BLK_PID);
            obs_reset(BLK_PID);
            let bw = unsafe { *BLK_W_HPA.0.get() };
            if bw != 0 {
                let _ = mm_free(bw);
                unsafe { *BLK_W_HPA.0.get() = 0 };
            }
            cascade_send(CMD_REG_SHUTDOWN, IP_PID, 6);
            true
        }
        (6, IP_PID) => {
            let _ = reclaim_blocks(IP_PID);
            let _ = reclaim_blocks(PM_PID);
            obs_reset(IP_PID);
            cascade_send(CMD_MM_SHUTDOWN, MM_PID, 7);
            true
        }
        (7, MM_PID) => {
            syscall::process_exit();
        }
        _ => false,
    }
}

fn handle_death_record(msg: &Message) {
    let dying = msg.sender as usize;
    let cause = payload_u32(msg, DEATH_CAUSE_OFF);
    let status = if cause == 0 {
        payload_u32(msg, DEATH_STATUS_OFF)
    } else {
        LAST_STATUS_FAULT
    };

    // 0. 有序关机级联期间系统服务（8 -> 6 -> 7 -> 4 -> 5 -> 3 -> 2）按序退出。
    let step = unsafe { *SHUTDOWN_STEP.0.get() };
    if handle_shutdown_death(step, dying) {
        return;
    }

    // 0.5. F5 服务监督树：运行期受监督常驻服务（3..=8）异常终止时原地回收并确定性重拉。
    if step == 0 {
        if let Some(svc_name) = supervised_service_name(dying) {
            respawn_supervised_service(dying, svc_name, cause);
            return;
        }
    }

    // 0.8. ADR-T6：若死亡进程自身是一个 `ShellSession`：
    // - 先清理该会话名下全部孤儿作业/管道；
    // - 若为顶层会话（槽位 0）且未处于系统关机中：回收该进程 4KiB 页后复用 `w_hpa` 原地自愈重拉新顶层交互会话；
    // - 若为嵌套子会话（槽位 1..3）：立即归还其 2MiB `w_hpa` 并释放会话槽，随后继续向下执行以向父会话投递其退出码。
    let mut was_child_shell = false;
    if let Some(dying_si) = session_idx_by_pid(dying) {
        teardown_shell_session_children(dying_si);
        let sess = unsafe {
            core::mem::replace(&mut (*SESSIONS.0.get())[dying_si], ShellSession::EMPTY)
        };
        if sess.is_top_level {
            if cause != 0 {
                audit_str("[service-pm] top-level /bin/shell (pid ");
                audit_dec(dying);
                audit_str(") terminated unexpectedly (cause=Fault) — reclaiming & respawning\n");
            } else {
                audit_str("[service-pm] top-level /bin/shell (pid ");
                audit_dec(dying);
                audit_str(") exited — respawning fresh login session\n");
            }
            release_process_resources(dying);
            if unsafe { *SYSTEM_SHUTTING_DOWN.0.get() } == 0
                && !ws_poweroff_pending()
                && sess.w_hpa != 0
            {
                boot_top_shell(sess.w_hpa, false);
            } else {
                if sess.w_hpa != 0 {
                    let _ = syscall::unmap_block(NET_PID, NET_SCRATCH_VA);
                    let _ = mm_free(sess.w_hpa);
                }
                if ws_poweroff_pending() {
                    begin_system_poweroff(false);
                }
            }
            return;
        } else {
            if sess.w_hpa != 0 && !mm_free(sess.w_hpa) {
                panic!("child shell block free failed");
            }
            was_child_shell = true;
        }
    }

    // 1. 并发内核管道阶段完成（无论哪个阶段先退出，均立即回收其 4KiB 页；全部阶段结束后统一回复所属父 Shell）。
    if let Some((si, idx)) = session_idx_by_pipe_pid(dying) {
        if cause != 0 {
            audit_str("[service-pm] process ");
            audit_dec(dying);
            audit_str(" terminated unexpectedly (cause=Fault) — reclaiming resources\n");
        }
        release_process_resources(dying);
        let (shell_pid, done) = unsafe {
            let s = &mut (*SESSIONS.0.get())[si];
            let p = &mut s.active_pipeline;
            p.alive[idx] = false;
            if idx + 1 == p.count {
                p.last_status = status;
            }
            let finished = if (0..p.count).all(|i| !p.alive[i]) {
                p.active = false;
                Some((p.last_pid, p.last_status))
            } else {
                None
            };
            (s.pid, finished)
        };
        if let Some((last_pid, last_status)) = done {
            publish_last_status(si, last_status);
            let _ = syscall::ipc_send(
                shell_pid,
                &launch_result(CMD_PIPE_GO, Error::Success, last_pid, last_status),
            );
        }
        return;
    }

    // 2. 后台 `&` 或 `fg` 作业退出：释放资源，后台作业转入 Done 等待所属会话 `jobs` 回收，`fg` 作业直接回复所属会话。
    let job_slot = unsafe {
        let jobs = &*JOBS.0.get();
        jobs.iter()
            .position(|j| j.used && j.pid == dying && j.state == JOB_STATE_RUNNING)
    };
    if let Some(slot_idx) = job_slot {
        if cause != 0 {
            audit_str("[service-pm] process ");
            audit_dec(dying);
            audit_str(" terminated unexpectedly (cause=Fault) — reclaiming resources\n");
        }
        release_process_resources(dying);
        let fg_reply = unsafe {
            let j = &mut (*JOBS.0.get())[slot_idx];
            if j.waiting_fg_reply {
                let info = (j.owner_shell_pid, j.job_id);
                *j = JobEntry::EMPTY;
                Some(info)
            } else {
                j.state = JOB_STATE_DONE;
                j.exit_status = status;
                None
            }
        };
        if let Some((owner_pid, job_id)) = fg_reply {
            maybe_reset_job_counter();
            if let Some(si) = session_idx_by_pid(owner_pid) {
                publish_last_status(si, status);
            }
            send_wait_job_reply(owner_pid, Error::Success, dying, job_id, status);
        }
        return;
    }

    // 3. 常规前台子进程（`CMD_EXEC` / `CMD_RUN`）。
    let j_si = session_idx_by_j_app_pid(dying);
    let e_si = session_idx_by_fg_pid(dying);
    let direct_elf = e_si
        .map(|si| unsafe { (&*SESSIONS.0.get())[si].fg_native })
        .unwrap_or(false);
    let j_is_path = j_si
        .map(|si| unsafe { (&*SESSIONS.0.get())[si].j_app_name == APP_PATH })
        .unwrap_or(false);

    if cause != 0 || !(direct_elf || was_child_shell || j_is_path) {
        audit_str("[service-pm] process ");
        audit_dec(dying);
        audit_str(" terminated unexpectedly (cause=");
        audit_str(if cause == 0 { "Exit" } else { "Fault" });
        audit_str(") — reclaiming resources\n");
    }

    release_process_resources(dying);

    if let Some(si) = j_si {
        j_app_freed(si, status);
    }

    if let Some(si) = e_si {
        publish_last_status(si, if direct_elf { status } else { LAST_STATUS_FAULT });
        exec_freed(si);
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
// Capability 权限管理（启动快照 + 时限授权 + CAP 模板 + 受控 SYSTEM 配置凭证）
// ---------------------------------------------------------------------------

fn cap_snapshot_record(pid: usize) {
    cap_scrub_process(pid);
    let user = unsafe { (&*POLICY.0.get()).policy.user_caps };
    unsafe { (*SNAPSHOTS.0.get()).slots[pid].caps = user };
}

/// 核心常驻系统服务（`1..=8`）恒定持有 `BASE_CAP_MASK`，
/// 避免持久化缩减 `user_caps` 后冷重启或监督树重拉导致基础服务自身无法完成启动挂载。
fn cap_snapshot_system(pid: usize) {
    cap_scrub_process(pid);
    unsafe { (*SNAPSHOTS.0.get()).slots[pid].caps = BASE_CAP_MASK };
}

fn push_ip_experimental(enabled: bool) {
    let mut req = Message::new();
    req.payload[0] = CMD_SET_EXPERIMENTAL;
    req.payload[4..8].copy_from_slice(&u32::from(enabled).to_le_bytes());
    assert_ok(syscall::ipc_send(IP_PID, &req), "ip set_experimental send");
    let _ = j_wait_msg(|m| m.sender as usize == IP_PID && m.payload[0] == CMD_SET_EXPERIMENTAL);
}

/// 启动阶段从 `service-store` 加载冷重启持久化的 S2 `SystemPolicy` 与自定义 CAP 模板。
/// 使用瞬时 2 MiB 隔离块传输，完成后立即归还 MM 块池（零常驻 RAM、绝不与 `SHELL_W_HPA` 共享）。
fn load_persisted_policy() {
    let Ok(hpa) = try_mm_alloc(POLICY_SCRATCH_VA_PM) else {
        klog("[service-pm][warn] policy load skipped: scratch alloc failed\n");
        return;
    };
    let mut req = Message::new();
    req.payload[0] = CMD_LOAD_POLICY;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    req.payload[12..16].copy_from_slice(&0u32.to_le_bytes());
    req.payload[16..20].copy_from_slice(&(POLICY_WIRE_MAX as u32).to_le_bytes());
    let send_err = syscall::ipc_send(ST_PID, &req);
    if send_err != Error::Success {
        let _ = mm_free(hpa);
        klog("[service-pm][warn] policy load send failed err=");
        klog_dec(send_err as usize);
        klog("\n");
        return;
    }
    let reply = j_wait_msg(|m| m.sender as usize == ST_PID && m.payload[0] == CMD_LOAD_POLICY);
    let err = payload_u32(&reply, 4);
    let len = payload_u64(&reply, 8) as usize;
    let mut wire = [0u8; POLICY_WIRE_MAX];
    if err == 0 && len > 0 && len <= POLICY_WIRE_MAX {
        for (i, slot) in wire[..len].iter_mut().enumerate() {
            *slot = vread8(POLICY_SCRATCH_VA_PM + i);
        }
    }
    let _ = mm_free(hpa);

    if err != 0 {
        klog("[service-pm][warn] policy load store err=");
        klog_dec(err as usize);
        klog(" (using defaults)\n");
        return;
    }
    if len == 0 {
        return;
    }
    if len > POLICY_WIRE_MAX {
        klog("[service-pm][warn] policy load oversize (using defaults)\n");
        return;
    }

    let res = unsafe {
        decode_policy_wire(
            &wire[..len],
            &mut *POLICY.0.get(),
            &mut *TEMPLATES.0.get(),
        )
    };
    match res {
        Ok(()) => {
            let policy = unsafe { (&*POLICY.0.get()).policy };
            let custom_count = unsafe { (&*TEMPLATES.0.get()).len().saturating_sub(3) };
            if policy.allow_experimental {
                push_ip_experimental(true);
            }
            audit_str("[service-pm][audit] policy restored max_safe_ttl_ms=");
            audit_dec(policy.max_safe_ttl_ms as usize);
            audit_str(" user_caps=");
            audit_hex8(policy.user_caps as usize);
            audit_str(" exp=");
            audit_str(if policy.allow_experimental { "on" } else { "off" });
            audit_str(" custom_templates=");
            audit_dec(custom_count);
            audit_str("\n");
        }
        Err(code) => {
            klog("[service-pm][warn] policy decode rejected err=");
            klog_dec(code as usize);
            klog(" (using defaults)\n");
        }
    }
}

/// 将当前 S2 `SystemPolicy` 与自定义 CAP 模板规范化编码并持久化至 `service-store`。
fn save_persisted_policy() {
    let mut wire = [0u8; POLICY_WIRE_MAX];
    let Some(len) =
        (unsafe { encode_policy_wire(&*POLICY.0.get(), &*TEMPLATES.0.get(), &mut wire) })
    else {
        klog("[service-pm][warn] policy encode failed\n");
        return;
    };
    let Ok(hpa) = try_mm_alloc(POLICY_SCRATCH_VA_PM) else {
        klog("[service-pm][warn] policy persist skipped: scratch alloc failed\n");
        return;
    };
    for (i, &b) in wire[..len].iter().enumerate() {
        vwrite8(POLICY_SCRATCH_VA_PM + i, b);
    }
    let mut req = Message::new();
    req.payload[0] = CMD_SAVE_POLICY;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    req.payload[12..16].copy_from_slice(&0u32.to_le_bytes());
    req.payload[16..20].copy_from_slice(&(len as u32).to_le_bytes());
    let send_err = syscall::ipc_send(ST_PID, &req);
    if send_err != Error::Success {
        let _ = mm_free(hpa);
        klog("[service-pm][warn] policy persist send failed err=");
        klog_dec(send_err as usize);
        klog("\n");
        return;
    }
    let reply = j_wait_msg(|m| m.sender as usize == ST_PID && m.payload[0] == CMD_SAVE_POLICY);
    let err = payload_u32(&reply, 4);
    let _ = mm_free(hpa);
    if err != 0 {
        klog("[service-pm][warn] policy persist failed err=");
        klog_dec(err as usize);
        klog("\n");
    }
}

fn cap_scrub_process(pid: usize) {
    cap_scrub_process_with_vfs_notify(pid, false);
}

fn cap_scrub_process_with_vfs_notify(pid: usize, exited_live: bool) {
    let released = unsafe { (*SNAPSHOTS.0.get()).clear(pid) };
    cap_revoke_impl(pid as u32, u32::MAX);
    let notify_fd_close =
        exited_live && pid > shared::SERVICE_PID_MAX && unsafe { *SHUTDOWN_STEP.0.get() == 0 };
    if released.is_some() || notify_fd_close {
        let pkg_id = released.unwrap_or(0);
        let mut req = Message::new();
        req.payload[0] = CMD_PROC_EXIT;
        req.payload[4..8].copy_from_slice(&(pid as u32).to_le_bytes());
        req.payload[8..12].copy_from_slice(&pkg_id.to_le_bytes());
        if syscall::ipc_send(VFS_PID, &req) == Error::Success {
            let ack =
                j_wait_msg(|m| m.sender as usize == VFS_PID && m.payload[0] == CMD_PROC_EXIT);
            assert!(payload_u32(&ack, 4) == 0, "vfs proc exit release failed");
        } else if released.is_some() {
            panic!("package tmp release send failed");
        }
    }
}

fn principal_of(pid: usize) -> Principal {
    let pkg_id = process_package(pid).map_or(0, |p| p.id.min(u16::MAX as u32) as u16);
    Principal::new(USER_ID, current_ws_id() as u16, pkg_id, pid as u16)
}

fn base_unscoped_caps_of(target: usize) -> u32 {
    if target == PM_PID {
        return ALL_USER_CAP_MASK;
    }
    unsafe {
        (&*SNAPSHOTS.0.get())
            .slots
            .get(target)
            .map_or(0, |s| s.caps)
    }
}

/// ADR-T5：子进程派生时严格按正交四元组 `Principal` 与 `GrantTable::inherit_to_child`（`max_depth > 0` 时 `depth - 1`）
/// 继承父进程作用域化授权；包实例（`package.is_some()`）仅继承包清单与父进程交集，绝不自动获得全局环境性用户权限。
fn create_app(
    parent: usize,
    gpa: usize,
    size: usize,
    va: usize,
    package: Option<AppPackage>,
) -> (Error, usize) {
    let user_caps = unsafe { (&*POLICY.0.get()).policy.user_caps };
    let mut allowed_mask = package.map_or(ALL_USER_CAP_MASK, |p| p.caps & !CAP_SAFE_ACCESS);
    if package.is_none() {
        let blocked_base = BASE_CAP_MASK & !user_caps;
        allowed_mask &= !blocked_base;
    }
    let parent_base = base_unscoped_caps_of(parent) & BASE_CAP_MASK & allowed_mask;
    let now = syscall::time();
    let needed = unsafe { (*GRANTS.0.get()).inheritable_count(parent as u16, allowed_mask, now) };
    let available = unsafe { (&*GRANTS.0.get()).free_slots() };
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
    snap.caps = parent_base;
    unsafe {
        (*GRANTS.0.get())
            .inherit_to_child(parent as u16, pid as u16, allowed_mask, now)
            .expect("inherit_to_child prechecked slots");
    }
    (Error::Success, pid)
}

fn cap_query_scoped_impl(target: usize, cap: u32, scope: &QueryScope) -> (Error, u64, u8) {
    if target == PM_PID {
        return (Error::Success, 0, GRANT_MAX_DEPTH);
    }
    let now = syscall::time();
    let snapshots = unsafe { &*SNAPSHOTS.0.get() };
    if let Some(snap) = snapshots.slots.get(target) {
        if let Some(package) = snap.package {
            if cap == CAP_SAFE_ACCESS {
                let (err, dl) = snapshots.safe_access(package, now);
                return (err, dl, 0);
            }
            if let QueryScope::PathSample { len, bytes } = scope {
                let sample = &bytes[..(*len as usize).min(GRANT_SAMPLE_MAX)];
                if path_within_prefix(b"/app", sample) || path_within_prefix(b"/deps", sample) {
                    if cap == CAP_FS_READ {
                        return (Error::Success, 0, 0);
                    }
                } else if path_within_prefix(b"/mnt", sample) {
                    if (package.caps & cap) != cap {
                        return (Error::CapDenied, 0, 0);
                    }
                    return unsafe {
                        (*GRANTS.0.get()).query_explicit_path(
                            target as u16,
                            cap,
                            scope,
                            b"/mnt",
                            now,
                        )
                    };
                } else if !path_within_prefix(b"/data", sample)
                    && !path_within_prefix(b"/safe", sample)
                    && !path_within_prefix(b"/tmp", sample)
                {
                    // ADR-T2：受限包进程对 7 根之外的路径（`/`、`/pkg`、`/bin`、`/trash`、`/shadow` 及根文件）零可见。
                    return (Error::CapDenied, 0, 0);
                }
            }
        }
    }
    if matches!(scope, QueryScope::ServiceTag(tag) if *tag == *b"asm ")
        && (cap & CAP_FS_WRITE) != 0
        && target >= SHELL_PID
        && !caller_in_top_level_session(target)
    {
        // ADR-T5 × ADR-T6：嵌套子会话严禁篡改工作区全局包装配图（`pkg apply`）或全局 `/bin` 动作视图（`pkg action` 写操作）。
        return (Error::CapDenied, 0, 0);
    }
    let base = base_unscoped_caps_of(target);
    unsafe { (*GRANTS.0.get()).query(target as u16, base, cap, scope, now) }
}

fn cap_query_impl(target: usize, cap: u32) -> (Error, u64) {
    let (err, dl, _) = cap_query_scoped_impl(target, cap, &QueryScope::Any);
    (err, dl)
}

fn cap_grant_impl(target: usize, cap: u32, deadline: u64) -> bool {
    unsafe {
        (*GRANTS.0.get()).grant(ScopedGrant {
            pid: target as u16,
            max_depth: GRANT_MAX_DEPTH,
            rights: cap,
            deadline,
            scope: GrantScope::Any,
        })
    }
}

fn cap_revoke_impl(target: u32, cap: u32) {
    if target == CAP_TARGET_USER {
        unsafe { (*POLICY.0.get()).revoke_user_caps(cap) };
        return;
    }
    unsafe {
        let _ = (*GRANTS.0.get()).revoke(target as u16, cap, &GrantScope::Any, false);
    }
}

fn handle_cap_query(msg: &Message) {
    let sender = msg.sender as usize;
    let target_raw = payload_u64(msg, 4);
    let target = if target_raw == CAP_TARGET_CALLER_SHELL as u64 {
        resolve_caller_shell_pid(sender)
    } else {
        target_raw as usize
    };
    let cap = payload_u32(msg, 12);
    let (err, deadline) = cap_query_impl(target, cap);
    obs_cap_check(target, err != Error::Success);
    let mut reply = Message::new();
    reply.payload[0] = CMD_CAP_QUERY;
    reply.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&deadline.to_le_bytes());
    let id = process_package(target).map_or(0, |p| p.id);
    reply.payload[CAP_QUERY_PACKAGE_OFF..CAP_QUERY_PACKAGE_OFF + 4]
        .copy_from_slice(&id.to_le_bytes());
    reply.payload[20..24].copy_from_slice(&(target as u32).to_le_bytes());
    let _ = syscall::ipc_send(sender, &reply);
}

fn handle_cap_query_scoped(msg: &Message) {
    let sender = msg.sender as usize;
    let raw = payload_bytes(msg);
    let mut reply = Message::new();
    match decode_scoped_query_req(&raw) {
        Ok((target_in, rights, scope)) => {
            let target = if target_in == TARGET_CALLER_SHELL_U16 {
                resolve_caller_shell_pid(sender)
            } else {
                target_in as usize
            };
            let (err, deadline, depth) = cap_query_scoped_impl(target, rights, &scope);
            obs_cap_check(target, err != Error::Success);
            let (slot_p1, realm) = process_package(target)
                .map_or((0, 0), |p| (p.slot.saturating_add(1), p.realm));
            encode_scoped_query_reply_pkg(
                &mut reply.payload,
                err,
                principal_of(target),
                deadline,
                depth,
                slot_p1,
                realm,
            );
        }
        Err(err) => {
            encode_scoped_query_reply(&mut reply.payload, err, Principal::default(), 0, 0);
        }
    }
    let _ = syscall::ipc_send(sender, &reply);
}

fn process_package(pid: usize) -> Option<AppPackage> {
    unsafe { (&*SNAPSHOTS.0.get()).slots.get(pid)?.package }
}

fn is_cmd_tag(pid: usize, tag: u32) -> bool {
    pid > NET_PID && pid < MAX_PROCS && unsafe { (*OBS.0.get())[pid].tag == tag }
}

fn is_caps_command(pid: usize) -> bool {
    is_cmd_tag(pid, TAG_CAPS)
}

fn is_ws_command(pid: usize) -> bool {
    is_cmd_tag(pid, TAG_WS)
}

fn is_ps_command(pid: usize) -> bool {
    is_cmd_tag(pid, TAG_PS)
}

fn is_top_command(pid: usize) -> bool {
    is_cmd_tag(pid, TAG_TOP)
}

fn is_dmesg_command(pid: usize) -> bool {
    is_cmd_tag(pid, TAG_DMESG)
}

fn is_free_command(pid: usize) -> bool {
    is_cmd_tag(pid, TAG_FREE)
}

fn is_uptime_command(pid: usize) -> bool {
    is_cmd_tag(pid, TAG_UPTIME)
}

fn is_kill_command(pid: usize) -> bool {
    is_cmd_tag(pid, TAG_KILL)
}

fn is_shutdown_command(pid: usize) -> bool {
    is_cmd_tag(pid, TAG_SHUTDOWN)
}

fn is_lsdev_command(pid: usize) -> bool {
    is_cmd_tag(pid, TAG_LSDEV)
}

fn is_fastfetch_command(pid: usize) -> bool {
    is_cmd_tag(pid, TAG_FASTFETCH)
}

fn handle_dev_list(sender: usize, msg: &Message) {
    let op = msg.payload[1];
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    let fastfetch_summary = is_fastfetch_command(sender) && op == DEV_LIST_OP_SUMMARY;
    if !is_shell_session(sender) && !is_lsdev_command(sender) && !fastfetch_summary {
        obs_cap_check(sender, true);
        match op {
            DEV_LIST_OP_ENTRY => {
                encode_dev_list_entry_reply(&mut reply.payload, Error::CapDenied, None)
            }
            _ => encode_dev_list_summary_reply(&mut reply.payload, Error::CapDenied, None),
        }
        let _ = syscall::ipc_send(sender, reply);
        return;
    }
    obs_cap_check(sender, false);
    let ws = current_ws_id();
    match op {
        DEV_LIST_OP_SUMMARY => match syscall::dev_info_summary() {
            Ok(sum) => encode_dev_list_summary_reply(
                &mut reply.payload,
                Error::Success,
                Some((sum, ws as u32)),
            ),
            Err(e) => encode_dev_list_summary_reply(&mut reply.payload, e, None),
        },
        DEV_LIST_OP_ENTRY => {
            let idx = payload_u32(msg, 4) as usize;
            match syscall::dev_info_entry(idx) {
                Ok(dev) => {
                    let driver_pid = if dev.owner_ws as usize == ws {
                        match dev.dev_class {
                            shared::dev_info::DEV_CLASS_VIRTIO_BLK => BLK_PID as u8,
                            shared::dev_info::DEV_CLASS_VIRTIO_NET => NET_PID as u8,
                            _ => 0,
                        }
                    } else {
                        0
                    };
                    encode_dev_list_entry_reply(
                        &mut reply.payload,
                        Error::Success,
                        Some((dev, driver_pid)),
                    );
                }
                Err(e) => encode_dev_list_entry_reply(&mut reply.payload, e, None),
            }
        }
        _ => encode_dev_list_summary_reply(&mut reply.payload, Error::InvalidArg, None),
    }
    let _ = syscall::ipc_send(sender, reply);
}

fn is_ps_or_top_command(pid: usize) -> bool {
    is_ps_command(pid) || is_top_command(pid)
}

fn mm_try_shrink(units: usize) -> Error {
    let mut req = Message::new();
    req.payload[0] = CMD_MM_SHRINK;
    req.payload[4..8].copy_from_slice(&(units as u32).to_le_bytes());
    let serr = syscall::ipc_send(MM_PID, &req);
    if serr != Error::Success {
        return serr;
    }
    let rep = j_wait_msg(|m| m.sender as usize == MM_PID && m.payload[0] == CMD_MM_SHRINK);
    syscall::err_of(payload_u32(&rep, 4) as usize)
}

fn handle_ws_op(sender: usize, msg: &Message) {
    let op = payload_u32(msg, 4);
    let top_freeze_thaw =
        is_top_command(sender) && matches!(op, shared::WS_OP_FREEZE | shared::WS_OP_THAW);
    let dmesg_dump = is_dmesg_command(sender) && op == shared::WS_OP_KLOG_DUMP;
    let free_quota =
        (is_free_command(sender) || is_fastfetch_command(sender)) && op == shared::WS_OP_QUOTA;
    let is_mutating_ws_op = matches!(
        op,
        shared::WS_OP_CREATE
            | shared::WS_OP_DESTROY
            | shared::WS_OP_RESTART
            | shared::WS_OP_SWITCH
            | shared::WS_OP_GROW
            | shared::WS_OP_SHRINK
            | shared::WS_OP_SET_NAME
            | shared::WS_OP_FREEZE
            | shared::WS_OP_THAW
            | shared::WS_OP_DAEMON
            | shared::WS_OP_SET_WEIGHT
    );
    let (err, data) = if (!is_shell_session(sender)
        && !is_ws_command(sender)
        && !top_freeze_thaw
        && !dmesg_dump
        && !free_quota)
        || (is_mutating_ws_op && !caller_in_top_level_session(sender))
    {
        obs_cap_check(sender, true);
        (Error::CapDenied, 0)
    } else {
        let arg1 = payload_u64(msg, 8) as usize;
        let arg2 = payload_u64(msg, 16) as usize;
        match op {
            shared::WS_OP_GROW => {
                let (qerr, cur_bytes) =
                    syscall::workspace(shared::WS_OP_QUOTA as usize, arg1, 0);
                if qerr != Error::Success {
                    (qerr, 0)
                } else {
                    let cur_blocks = cur_bytes / MEGAPAGE;
                    let gate = unsafe { &*POLICY.0.get() };
                    match gate.check_ws_grow(arg1, cur_blocks, arg2) {
                        Ok(()) => syscall::workspace(op as usize, arg1, arg2),
                        Err(err) => (err, 0),
                    }
                }
            }
            shared::WS_OP_SHRINK => {
                let my_ws = current_ws_id();
                if arg1 == my_ws {
                    let merr = mm_try_shrink(arg2);
                    if merr != Error::Success {
                        (merr, 0)
                    } else {
                        syscall::workspace(op as usize, arg1, arg2)
                    }
                } else {
                    let (serr, st) = syscall::workspace(shared::WS_OP_STATUS as usize, arg1, 0);
                    if serr == Error::Success
                        && (st & shared::WS_STATUS_FLAG_INTERACTIVE) != 0
                        && (st & 0x0F) != shared::WS_STATE_DEAD as usize
                    {
                        // 禁止跨租户直接缩容其他存活交互工作区（须经其自身 service-mm 校验尾部空闲）。
                        (Error::CapDenied, 0)
                    } else {
                        syscall::workspace(op as usize, arg1, arg2)
                    }
                }
            }
            shared::WS_OP_SET_NAME => {
                let ws_id = payload_u32(msg, 8) as usize;
                let lo = payload_u64(msg, 12) as usize;
                let hi = payload_u64(msg, 20) as usize;
                syscall::workspace3(op as usize, ws_id, lo, hi)
            }
            shared::WS_OP_DESTROY if arg1 >= 8 => (Error::InvalidArg, 0),
            shared::WS_OP_LIST
            | shared::WS_OP_STATUS
            | shared::WS_OP_CREATE
            | shared::WS_OP_DESTROY
            | shared::WS_OP_RESTART
            | shared::WS_OP_SWITCH
            | shared::WS_OP_SELF
            | shared::WS_OP_QUOTA
            | shared::WS_OP_CHAN_METRICS
            | shared::WS_OP_FREEZE
            | shared::WS_OP_THAW
            | shared::WS_OP_DAEMON
            | shared::WS_OP_FG_EPOCH
            | shared::WS_OP_VCON_DUMP
            | shared::WS_OP_KLOG_DUMP
            | shared::WS_OP_GET_NAME
            | shared::WS_OP_SET_WEIGHT
            | shared::WS_OP_SCHED_INFO => syscall::workspace(op as usize, arg1, arg2),
            _ => (Error::InvalidArg, 0),
        }
    };
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_WS_OP;
    reply.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&(data as u64).to_le_bytes());
    let _ = syscall::ipc_send(sender, reply);
}

fn store_load_blueprint() -> Result<Option<BlueprintWire>, Error> {
    let hpa = try_mm_alloc(POLICY_SCRATCH_VA_PM)?;
    let mut req = Message::new();
    req.payload[0] = CMD_LOAD_BLUEPRINT;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    req.payload[12..16].copy_from_slice(&0u32.to_le_bytes());
    req.payload[16..20].copy_from_slice(&(BLUEPRINT_WIRE_MAX as u32).to_le_bytes());
    let send_err = syscall::ipc_send(ST_PID, &req);
    if send_err != Error::Success {
        let _ = mm_free(hpa);
        return Err(send_err);
    }
    let reply = j_wait_msg(|m| m.sender as usize == ST_PID && m.payload[0] == CMD_LOAD_BLUEPRINT);
    let err = payload_u32(&reply, 4);
    let len = payload_u64(&reply, 8) as usize;
    let mut wire = [0u8; BLUEPRINT_WIRE_MAX];
    if err == 0 && len > 0 && len <= BLUEPRINT_WIRE_MAX {
        for (i, slot) in wire[..len].iter_mut().enumerate() {
            *slot = vread8(POLICY_SCRATCH_VA_PM + i);
        }
    }
    let _ = mm_free(hpa);
    if err != 0 {
        return Err(Error::InvalidArg);
    }
    if len == 0 {
        return Ok(None);
    }
    if len > BLUEPRINT_WIRE_MAX {
        return Err(Error::NoSpace);
    }
    decode_blueprint_wire(&wire[..len]).map(Some)
}

fn store_save_blueprint_bytes(bytes: &[u8]) -> Result<(), Error> {
    if bytes.len() > BLUEPRINT_WIRE_MAX {
        return Err(Error::NoSpace);
    }
    let hpa = if bytes.is_empty() {
        0
    } else {
        let block = try_mm_alloc(POLICY_SCRATCH_VA_PM)?;
        for (i, &b) in bytes.iter().enumerate() {
            vwrite8(POLICY_SCRATCH_VA_PM + i, b);
        }
        block
    };
    let mut req = Message::new();
    req.payload[0] = CMD_SAVE_BLUEPRINT;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    req.payload[12..16].copy_from_slice(&0u32.to_le_bytes());
    req.payload[16..20].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
    let send_err = syscall::ipc_send(ST_PID, &req);
    if send_err != Error::Success {
        if hpa != 0 {
            let _ = mm_free(hpa);
        }
        return Err(send_err);
    }
    let reply = j_wait_msg(|m| m.sender as usize == ST_PID && m.payload[0] == CMD_SAVE_BLUEPRINT);
    if hpa != 0 {
        let _ = mm_free(hpa);
    }
    if payload_u32(&reply, 4) == 0 {
        Ok(())
    } else {
        Err(Error::InvalidArg)
    }
}

fn apply_staged_boot_blueprint() {
    let Ok(Some(bp)) = store_load_blueprint() else {
        return;
    };
    unsafe {
        *NEXT_BLUEPRINT_SEQ.0.get() = bp.revision;
    }
    let ws_id = syscall::my_ws_id();
    if (bp.flags & BP_FLAG_HAS_PACKAGES) != 0 {
        if let Some(catalog) = query_unified_catalog_pm() {
            if let Ok(sel) =
                catalog.selection_from_revisions(bp.pkg_revisions[..bp.pkg_count as usize].iter(), ws_id)
            {
                let mut sreq = Message::new();
                sreq.payload[0] = CMD_SAVE_PACKAGES;
                sreq.payload[8..16].copy_from_slice(&sel.to_u64().to_le_bytes());
                if syscall::ipc_send(ST_PID, &sreq) == Error::Success {
                    let _ = j_wait_msg(|m| {
                        m.sender as usize == ST_PID && m.payload[0] == CMD_SAVE_PACKAGES
                    });
                }
            }
        }
    }
    let mut policy_changed = false;
    unsafe {
        let gate = &mut *POLICY.0.get();
        if (bp.flags & BP_FLAG_HAS_EXP) != 0 {
            let _ = gate.apply_allow_experimental(u32::from(bp.allow_experimental));
            push_ip_experimental(gate.policy.allow_experimental);
            policy_changed = true;
        }
        if (bp.flags & BP_FLAG_HAS_MAX_TTL) != 0 {
            let _ = gate.apply_max_safe_ttl(bp.max_safe_ttl_ms);
            policy_changed = true;
        }
        if (bp.flags & BP_FLAG_HAS_USER_CAPS) != 0 {
            let _ = gate.apply_user_caps(bp.user_caps);
            policy_changed = true;
        }
    }
    if policy_changed {
        save_persisted_policy();
    }
    let _ = store_save_blueprint_bytes(&[]);
    unsafe {
        *APPLIED_BLUEPRINT_REV.0.get() = bp.revision;
    }
    audit_str("[service-pm][blueprint] applied next-boot blueprint rev=");
    audit_dec(bp.revision as usize);
    audit_str("\n");
}

fn mm_map_owned_block(hpa: usize, owner_pid: usize, va: usize, perm: usize) -> Result<(), Error> {
    let mut req = Message::new();
    req.payload[0] = CMD_MAP;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    req.payload[12..20].copy_from_slice(&(va as u64).to_le_bytes());
    req.payload[20..28].copy_from_slice(&(perm as u64).to_le_bytes());
    req.payload[28..32].copy_from_slice(&(owner_pid as u32).to_le_bytes());
    let err = syscall::ipc_send(MM_PID, &req);
    if err != Error::Success {
        return Err(err);
    }
    let rep = j_wait_msg(|m| m.sender as usize == MM_PID && m.payload[0] == CMD_MAP);
    let code = payload_u32(&rep, 4) as usize;
    let status = syscall::err_of(code);
    if status == Error::Success {
        Ok(())
    } else {
        Err(status)
    }
}

fn mm_map_caller_lease(caller_pid: usize, va: usize, perm: usize) -> Result<(), Error> {
    mm_map_owned_block(0, caller_pid, va, perm)
}

fn push_bp_str(dst: &mut [u8], pos: &mut usize, s: &str) {
    let n = s.len().min(dst.len().saturating_sub(*pos));
    dst[*pos..*pos + n].copy_from_slice(&s.as_bytes()[..n]);
    *pos += n;
}

fn push_bp_dec(dst: &mut [u8], pos: &mut usize, n: usize) {
    let mut buf = [0u8; 20];
    let d = sos_services::console::decimal_bytes(n, &mut buf);
    let c = d.len().min(dst.len().saturating_sub(*pos));
    dst[*pos..*pos + c].copy_from_slice(&d[..c]);
    *pos += c;
}

fn push_bp_hex8(dst: &mut [u8], pos: &mut usize, v: u8) {
    push_bp_str(dst, pos, "0x");
    for shift in [4u8, 0u8] {
        let nib = (v >> shift) & 0x0f;
        let ch = if nib < 10 { b'0' + nib } else { b'a' + nib - 10 };
        if *pos < dst.len() {
            dst[*pos] = ch;
            *pos += 1;
        }
    }
}

fn push_bp_selection(dst: &mut [u8], pos: &mut usize, sel: ActiveSelection) {
    push_bp_str(dst, pos, "[");
    if let Some(catalog) = query_unified_catalog_pm() {
        let mut first = true;
        for (slot, realm) in sel.iter() {
            if let Some(pkg) = catalog.get(slot) {
                if !first {
                    push_bp_str(dst, pos, ", ");
                }
                first = false;
                if !pkg.is_official() {
                    push_bp_str(dst, pos, pkg.source);
                    push_bp_str(dst, pos, "/");
                }
                push_bp_str(dst, pos, pkg.name);
                push_bp_str(dst, pos, "@");
                push_bp_dec(dst, pos, realm as usize);
                push_bp_str(dst, pos, ":");
                push_bp_str(dst, pos, pkg.version);
            }
        }
    }
    push_bp_str(dst, pos, "]");
}

fn query_running_selection() -> ActiveSelection {
    let mut req = Message::new();
    req.payload[0] = CMD_ACTIVE_PACKAGES;
    if syscall::ipc_send(IP_PID, &req) != Error::Success {
        return ActiveSelection::EMPTY;
    }
    let rep = j_wait_msg(|m| m.sender as usize == IP_PID && m.payload[0] == CMD_ACTIVE_PACKAGES);
    ActiveSelection::from_u64(payload_u64(&rep, 8))
}

fn handle_blueprint(sender: usize, msg: &Message) {
    let mut rep = Message::new();
    rep.payload[0] = CMD_BLUEPRINT;
    let op = msg.payload[1];
    if (!is_ws_command(sender) && !is_shell_session(sender))
        || process_package(sender).is_some()
        || (matches!(op, BLUEPRINT_OP_CLEAR | BLUEPRINT_OP_STAGE)
            && !caller_in_top_level_session(sender))
    {
        obs_cap_check(sender, true);
        rep.payload[4..8].copy_from_slice(&(Error::CapDenied as u32).to_le_bytes());
        let _ = syscall::ipc_send(sender, &rep);
        return;
    }
    match op {
        BLUEPRINT_OP_CLEAR => {
            let err = store_save_blueprint_bytes(&[]).err().unwrap_or(Error::Success);
            rep.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
            let _ = syscall::ipc_send(sender, &rep);
        }
        BLUEPRINT_OP_STAGE => {
            let flags = msg.payload[2];
            let exp_raw = msg.payload[3];
            let max_ttl = payload_u32(msg, 4);
            let ucaps = payload_u32(msg, 8);
            let graph_len = payload_u32(msg, 12) as usize;
            let result = (|| -> Result<u32, Error> {
                if flags == 0 || (flags & !BP_ALL_FLAGS) != 0 {
                    return Err(Error::InvalidArg);
                }
                let mut check_gate = SystemGate::new();
                if (flags & BP_FLAG_HAS_EXP) != 0 {
                    check_gate
                        .apply_allow_experimental(u32::from(exp_raw))
                        .map_err(|e| syscall::err_of(e as usize))?;
                } else if exp_raw != 0 {
                    return Err(Error::InvalidArg);
                }
                if (flags & BP_FLAG_HAS_MAX_TTL) != 0 {
                    check_gate
                        .apply_max_safe_ttl(max_ttl)
                        .map_err(|e| syscall::err_of(e as usize))?;
                }
                if (flags & BP_FLAG_HAS_USER_CAPS) != 0 {
                    check_gate
                        .apply_user_caps(ucaps)
                        .map_err(|e| syscall::err_of(e as usize))?;
                }
                let mut pkg_count = 0u8;
                let mut pkg_revisions = [[0u8; 32]; 4];
                if (flags & BP_FLAG_HAS_PACKAGES) != 0 {
                    if graph_len > 512 {
                        return Err(Error::NoSpace);
                    }
                    let mut graph_buf = [0u8; 512];
                    if graph_len > 0 {
                        mm_map_caller_lease(sender, BLUEPRINT_CLIENT_VA_PM, PERM_R)?;
                        for (i, b) in graph_buf[..graph_len].iter_mut().enumerate() {
                            *b = vread8(BLUEPRINT_CLIENT_VA_PM + DATA_OFF + i);
                        }
                        let _ = syscall::unmap_block(PM_PID, BLUEPRINT_CLIENT_VA_PM);
                    }
                    let ws_id = syscall::my_ws_id();
                    let catalog = query_unified_catalog_pm().ok_or(Error::InvalidArg)?;
                    let sel = catalog.parse_graph_for_ws(&graph_buf[..graph_len], ws_id)?;
                    let mut vreq = Message::new();
                    vreq.payload[0] = CMD_VALIDATE_GRAPH;
                    vreq.payload[8..16].copy_from_slice(&sel.to_u64().to_le_bytes());
                    let verr = syscall::ipc_send(IP_PID, &vreq);
                    if verr != Error::Success {
                        return Err(verr);
                    }
                    let vrep = j_wait_msg(|m| {
                        m.sender as usize == IP_PID && m.payload[0] == CMD_VALIDATE_GRAPH
                    });
                    let vstatus = syscall::err_of(payload_u32(&vrep, 4) as usize);
                    if vstatus != Error::Success {
                        return Err(vstatus);
                    }
                    for (slot, realm) in sel.iter() {
                        pkg_revisions[pkg_count as usize] =
                            catalog.revision_for_realm(slot, realm).ok_or(Error::InvalidArg)?;
                        pkg_count += 1;
                    }
                }
                let prev_pending = store_load_blueprint()
                    .ok()
                    .flatten()
                    .map_or(0, |b| b.revision);
                let next_rev = unsafe {
                    let cur = (*NEXT_BLUEPRINT_SEQ.0.get()).max(prev_pending);
                    let nr = cur.saturating_add(1).max(1);
                    *NEXT_BLUEPRINT_SEQ.0.get() = nr;
                    nr
                };
                let bp = BlueprintWire {
                    revision: next_rev,
                    flags,
                    allow_experimental: exp_raw == 1,
                    max_safe_ttl_ms: if (flags & BP_FLAG_HAS_MAX_TTL) != 0 { max_ttl } else { 0 },
                    user_caps: if (flags & BP_FLAG_HAS_USER_CAPS) != 0 { ucaps } else { 0 },
                    pkg_count,
                    pkg_revisions,
                };
                let mut wire = [0u8; BLUEPRINT_WIRE_MAX];
                let n = encode_blueprint_wire(&bp, &mut wire)?;
                store_save_blueprint_bytes(&wire[..n])?;
                Ok(next_rev)
            })();
            match result {
                Ok(rev) => {
                    rep.payload[4..8].copy_from_slice(&0u32.to_le_bytes());
                    rep.payload[8..12].copy_from_slice(&rev.to_le_bytes());
                }
                Err(err) => {
                    rep.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
                }
            }
            let _ = syscall::ipc_send(sender, &rep);
        }
        BLUEPRINT_OP_STATUS => {
            let pending = match store_load_blueprint() {
                Ok(p) => p,
                Err(err) => {
                    rep.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
                    let _ = syscall::ipc_send(sender, &rep);
                    return;
                }
            };
            if let Err(err) = mm_map_caller_lease(sender, BLUEPRINT_CLIENT_VA_PM, PERM_RW) {
                rep.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
                let _ = syscall::ipc_send(sender, &rep);
                return;
            }
            let ws_id = current_ws_id();
            let applied_rev = unsafe { *APPLIED_BLUEPRINT_REV.0.get() };
            let policy = unsafe { (&*POLICY.0.get()).policy };
            let running_sel = query_running_selection();
            let mut text = [0u8; 768];
            let mut pos = 0usize;
            push_bp_str(&mut text, &mut pos, "ws ");
            push_bp_dec(&mut text, &mut pos, ws_id);
            push_bp_str(
                &mut text,
                &mut pos,
                " local-control-plane: autonomous (pm=1 mm=2 reg=3 store=4 blk=5 vfs=6 asm=7 net=8)\nrunning: applied_rev=",
            );
            push_bp_dec(&mut text, &mut pos, applied_rev as usize);
            push_bp_str(&mut text, &mut pos, " exp=");
            push_bp_str(&mut text, &mut pos, if policy.allow_experimental { "on" } else { "off" });
            push_bp_str(&mut text, &mut pos, " max_safe_ttl_ms=");
            push_bp_dec(&mut text, &mut pos, policy.max_safe_ttl_ms as usize);
            push_bp_str(&mut text, &mut pos, " user_caps=");
            push_bp_hex8(&mut text, &mut pos, policy.user_caps as u8);
            push_bp_str(&mut text, &mut pos, " packages=");
            push_bp_selection(&mut text, &mut pos, running_sel);
            push_bp_str(&mut text, &mut pos, "\npending_next_boot: ");
            let mut pending_rev = 0u32;
            if let Some(bp) = pending {
                pending_rev = bp.revision;
                push_bp_str(&mut text, &mut pos, "rev=");
                push_bp_dec(&mut text, &mut pos, bp.revision as usize);
                push_bp_str(&mut text, &mut pos, " flags=");
                push_bp_hex8(&mut text, &mut pos, bp.flags);
                if (bp.flags & BP_FLAG_HAS_EXP) != 0 {
                    push_bp_str(&mut text, &mut pos, " exp=");
                    push_bp_str(&mut text, &mut pos, if bp.allow_experimental { "on" } else { "off" });
                }
                if (bp.flags & BP_FLAG_HAS_MAX_TTL) != 0 {
                    push_bp_str(&mut text, &mut pos, " max_safe_ttl_ms=");
                    push_bp_dec(&mut text, &mut pos, bp.max_safe_ttl_ms as usize);
                }
                if (bp.flags & BP_FLAG_HAS_USER_CAPS) != 0 {
                    push_bp_str(&mut text, &mut pos, " user_caps=");
                    push_bp_hex8(&mut text, &mut pos, bp.user_caps as u8);
                }
                if (bp.flags & BP_FLAG_HAS_PACKAGES) != 0 {
                    push_bp_str(&mut text, &mut pos, " packages=");
                    let staged_sel = query_unified_catalog_pm()
                        .and_then(|c| {
                            c.selection_from_revisions(
                                bp.pkg_revisions[..bp.pkg_count as usize].iter(),
                                ws_id as u32,
                            )
                            .ok()
                        })
                        .unwrap_or(ActiveSelection::EMPTY);
                    push_bp_selection(&mut text, &mut pos, staged_sel);
                }
                push_bp_str(&mut text, &mut pos, "\n");
            } else {
                push_bp_str(&mut text, &mut pos, "none\n");
            }
            for (i, &b) in text[..pos].iter().enumerate() {
                vwrite8(BLUEPRINT_CLIENT_VA_PM + DATA_OFF + i, b);
            }
            let _ = syscall::unmap_block(PM_PID, BLUEPRINT_CLIENT_VA_PM);
            rep.payload[4..8].copy_from_slice(&0u32.to_le_bytes());
            rep.payload[8..12].copy_from_slice(&(pos as u32).to_le_bytes());
            rep.payload[12..16].copy_from_slice(&pending_rev.to_le_bytes());
            rep.payload[16..20].copy_from_slice(&applied_rev.to_le_bytes());
            let _ = syscall::ipc_send(sender, &rep);
        }
        _ => {
            rep.payload[4..8].copy_from_slice(&(Error::InvalidArg as u32).to_le_bytes());
            let _ = syscall::ipc_send(sender, &rep);
        }
    }
}

fn check_handle_probe() -> (Error, usize) {
    // 0. 验证即使具备 KCAP_DEV_MAP 的 PM 亦无法将 UART 页（0x1000_0000）U=1 映射进用户空间，
    //    且包目录槽（0x8960_0000）拒绝可写或可执行映射。
    if syscall::map_page(
        PM_PID,
        PAGE_SCRATCH_VA_PM + ELF_PAGE_SIZE,
        shared::virt_mmio::UART,
        PAGE_PERM_RW,
    ) != Error::CapDenied
        || syscall::map_block(PM_PID, 0x4120_0000, PKG_CACHE_GPA, PERM_RW) != Error::InvalidArg
        || syscall::map_block(PM_PID, 0x4120_0000, PKG_CACHE_GPA, PERM_RX) != Error::InvalidArg
        || syscall::irq_bind(10, PM_PID) != Error::InvalidArg
    {
        return (Error::InvalidArg, 0);
    }

    // 1. 先创建临时 Suspended 探针进程 p1，使转授句柄随 p1 回收而不占用 SHELL_PID 句柄槽。
    let (ce1, p1) = syscall::process_create(0, 0, 0x4010_0000);
    if ce1 != Error::Success || p1 == 0 {
        return (
            if ce1 == Error::Success {
                Error::NoFreeSlot
            } else {
                ce1
            },
            0,
        );
    }

    // 2. 单调权限收窄：铸造 SEND|GRANT 句柄并收窄转授给临时进程 p1。
    let (e_mint, h_delegable) =
        syscall::handle_mint(PM_PID, HANDLE_RIGHT_SEND | HANDLE_RIGHT_GRANT);
    if e_mint != Error::Success {
        let _ = syscall::process_abort(p1);
        return (e_mint, 0);
    }
    let (e_grant, _) = syscall::handle_grant(h_delegable, p1, HANDLE_RIGHT_SEND);
    let _ = syscall::handle_drop(h_delegable);
    if e_grant != Error::Success {
        let _ = syscall::process_abort(p1);
        return (e_grant, 0);
    }

    // 3. 真实 PID 槽位复用 ABA 防护探针（保持 stale_h 至复用进程 p2 存活后实测代数失配）。
    let (me1, stale_h) = syscall::handle_mint(p1, HANDLE_RIGHT_SEND);
    if me1 != Error::Success {
        let _ = syscall::process_abort(p1);
        return (me1, 0);
    }
    let abort1 = syscall::process_abort(p1);
    if abort1 != Error::Success {
        let _ = syscall::handle_drop(stale_h);
        return (abort1, 0);
    }

    let (ce2, p2) = syscall::process_create(0, 0, 0x4010_0000);
    if ce2 != Error::Success || p2 != p1 {
        let _ = syscall::handle_drop(stale_h);
        if ce2 == Error::Success && p2 != 0 {
            let _ = syscall::process_abort(p2);
        }
        return (Error::InvalidArg, 0);
    }

    let probe_msg = Message::new();
    let aba_err = syscall::handle_send(stale_h, &probe_msg);
    let _ = syscall::handle_drop(stale_h);
    if aba_err != Error::InvalidPid {
        let _ = syscall::process_abort(p2);
        return (Error::InvalidArg, 0);
    }

    let (me2, fresh_h) = syscall::handle_mint(p2, HANDLE_RIGHT_SEND);
    if me2 != Error::Success {
        let _ = syscall::process_abort(p2);
        return (me2, 0);
    }
    let fresh_err = syscall::handle_send(fresh_h, &probe_msg);
    let _ = syscall::handle_drop(fresh_h);
    let abort_err = syscall::process_abort(p2);
    if fresh_err != Error::Success {
        return (fresh_err, 0);
    }
    if abort_err != Error::Success {
        return (abort_err, 0);
    }
    (Error::Success, p1)
}

fn handle_check_handle(sender: usize) {
    let (err, reused_pid) = if !is_shell_session(sender) && !is_caps_command(sender) {
        obs_cap_check(sender, true);
        (Error::CapDenied, 0)
    } else {
        check_handle_probe()
    };
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_CHECK_HANDLE;
    reply.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    reply.payload[8..12].copy_from_slice(&(reused_pid as u32).to_le_bytes());
    let _ = syscall::ipc_send(sender, reply);
}

fn handle_pkg_safe(msg: &Message) {
    let sender = msg.sender as usize;
    let raw = payload_bytes(msg);
    let op = raw[1];
    let name_len = raw[2] as usize;
    let ttl_ms = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
    let max_ttl = unsafe { (&*POLICY.0.get()).policy.max_safe_ttl_ms };
    let status = if !is_caps_command(sender) || !caller_in_top_level_session(sender) {
        Error::CapDenied
    } else if !matches!(op, PKG_SAFE_GRANT | PKG_SAFE_REVOKE) {
        Error::InvalidArg
    } else if op == PKG_SAFE_GRANT && (ttl_ms == 0 || ttl_ms > max_ttl) {
        Error::InvalidArg
    } else if op == PKG_SAFE_REVOKE && ttl_ms != 0 {
        Error::InvalidArg
    } else if name_len == 0 {
        Error::InvalidArg
    } else if name_len > PKG_SAFE_NAME_MAX {
        Error::NotFound
    } else if let Ok(spec) = core::str::from_utf8(&raw[8..8 + name_len]) {
        let ws_id = syscall::my_ws_id();
        if let Some(id) =
            query_unified_catalog_pm().and_then(|catalog| catalog.find_visible_name_id(spec, ws_id))
        {
            let deadline = if op == PKG_SAFE_GRANT {
                syscall::time().saturating_add(ms_to_ticks(ttl_ms))
            } else {
                0
            };
            unsafe { (*SNAPSHOTS.0.get()).set_safe_deadline(id, deadline) };
            Error::Success
        } else {
            Error::NotFound
        }
    } else {
        Error::InvalidArg
    };
    if status == Error::CapDenied {
        obs_cap_check(sender, true);
    }
    let mut reply = Message::new();
    reply.payload[0] = CMD_PKG_SAFE;
    reply.payload[4..8].copy_from_slice(&(status as u32).to_le_bytes());
    let _ = syscall::ipc_send(sender, &reply);
}

fn handle_cap_grant(msg: &Message) {
    let sender = msg.sender as usize;
    let target_raw_in = payload_u64(msg, 4);
    let target_raw = if target_raw_in == CAP_TARGET_CALLER_SHELL as u64 {
        resolve_caller_shell_pid(sender) as u64
    } else {
        target_raw_in
    };
    let target = target_raw as usize;
    let cap = payload_u32(msg, 12);
    let deadline = payload_u64(msg, 16);
    let manages_caps =
        (is_shell_session(sender) || is_caps_command(sender)) && caller_in_top_level_session(sender);
    let status = if !manages_caps
        || target_raw == CAP_TARGET_USER as u64
        || target_raw <= NET_PID as u64
        || target_raw >= MAX_PROCS as u64
        || process_package(target).is_some()
    {
        Error::CapDenied
    } else if (cap & !ALL_USER_CAP_MASK) != 0 {
        Error::InvalidArg
    } else if (cap & CAP_SAFE_ACCESS) != 0 {
        let now = syscall::time();
        let gate = unsafe { &*POLICY.0.get() };
        if gate.check_safe_deadline(now, deadline).is_err() {
            Error::InvalidArg
        } else if cap_grant_impl(target, cap, deadline) {
            Error::Success
        } else {
            Error::NoFreeSlot
        }
    } else if cap_grant_impl(target, cap, deadline) {
        Error::Success
    } else {
        Error::NoFreeSlot
    };
    if status == Error::CapDenied {
        obs_cap_check(sender, true);
    }
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_CAP_GRANT;
    reply.payload[4..8].copy_from_slice(&(status as u32).to_le_bytes());
    reply.payload[8..12].copy_from_slice(&(target as u32).to_le_bytes());
    let _ = syscall::ipc_send(sender, reply);
}

fn handle_cap_revoke(msg: &Message) {
    let sender = msg.sender as usize;
    let target_in = payload_u64(msg, 4) as u32;
    let target = if target_in == CAP_TARGET_CALLER_SHELL {
        resolve_caller_shell_pid(sender) as u32
    } else {
        target_in
    };
    let cap = payload_u32(msg, 12);
    let can_revoke = (is_shell_session(sender) || is_caps_command(sender))
        && if target == CAP_TARGET_USER {
            caller_in_top_level_session(sender)
        } else {
            target > NET_PID as u32
                && (target as usize) < MAX_PROCS
                && caller_can_manage_target(sender, target as usize)
        };
    let status = if can_revoke {
        cap_revoke_impl(target, cap);
        Error::Success
    } else {
        obs_cap_check(sender, true);
        Error::CapDenied
    };
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_CAP_REVOKE;
    reply.payload[4..8].copy_from_slice(&(status as u32).to_le_bytes());
    reply.payload[8..12].copy_from_slice(&target.to_le_bytes());
    let _ = syscall::ipc_send(sender, reply);
}

fn handle_cap_grant_scoped(sender: usize, msg: &Message) {
    let raw = payload_bytes(msg);
    let mut target_out = 0usize;
    let status = match decode_scoped_grant_req(&raw) {
        Err(err) => err,
        Ok(req) => {
            let target = if req.target_pid == TARGET_CALLER_SHELL_U16 {
                resolve_caller_shell_pid(sender)
            } else {
                req.target_pid as usize
            };
            target_out = target;
            if req.target_pid == TARGET_USER_U16
                || target <= NET_PID
                || target >= MAX_PROCS
                || process_package(target).is_some()
            {
                Error::CapDenied
            } else if req.rights == 0 || (req.rights & !ALL_USER_CAP_MASK) != 0 {
                Error::InvalidArg
            } else {
                let now = syscall::time();
                let deadline_res = if (req.rights & CAP_SAFE_ACCESS) != 0 {
                    if req.ttl_ms == 0 {
                        Err(Error::InvalidArg)
                    } else {
                        let dl = now.saturating_add(ms_to_ticks(req.ttl_ms));
                        let gate = unsafe { &*POLICY.0.get() };
                        if gate.check_safe_deadline(now, dl).is_err() {
                            Err(Error::InvalidArg)
                        } else {
                            Ok(dl)
                        }
                    }
                } else if req.ttl_ms == 0 {
                    Ok(FS_GRANT_DEADLINE)
                } else {
                    Ok(now.saturating_add(ms_to_ticks(req.ttl_ms)))
                };
                match deadline_res {
                    Err(e) => e,
                    Ok(deadline) => {
                        let entry = ScopedGrant {
                            pid: target as u16,
                            max_depth: req.max_depth,
                            rights: req.rights,
                            deadline,
                            scope: req.scope,
                        };
                        if req.delegate {
                            match unsafe {
                                (*GRANTS.0.get()).delegate_narrowed(
                                    sender as u16,
                                    base_unscoped_caps_of(sender),
                                    entry,
                                    now,
                                )
                            } {
                                Ok(()) => Error::Success,
                                Err(e) => e,
                            }
                        } else if (is_shell_session(sender) || is_caps_command(sender))
                            && caller_in_top_level_session(sender)
                        {
                            if unsafe { (*GRANTS.0.get()).grant(entry) } {
                                Error::Success
                            } else {
                                Error::NoFreeSlot
                            }
                        } else if (is_shell_session(sender) || is_caps_command(sender))
                            && caller_can_manage_target(sender, target)
                        {
                            // ADR-T5：嵌套子会话严禁绕过父授权凭空签发能力，强制走 `delegate_narrowed` 单调收窄校验。
                            let grantor = resolve_caller_shell_pid(sender);
                            let grantor_base = base_unscoped_caps_of(grantor);
                            let mut narrowed = entry;
                            if req.max_depth == GRANT_MAX_DEPTH {
                                if let Some(avail) = unsafe {
                                    (*GRANTS.0.get()).max_delegable_depth(
                                        grantor as u16,
                                        grantor_base,
                                        narrowed.rights,
                                        narrowed.deadline,
                                        &narrowed.scope,
                                        now,
                                    )
                                } {
                                    narrowed.max_depth = narrowed.max_depth.min(avail);
                                }
                            }
                            match unsafe {
                                (*GRANTS.0.get()).delegate_narrowed(
                                    grantor as u16,
                                    grantor_base,
                                    narrowed,
                                    now,
                                )
                            } {
                                Ok(()) => Error::Success,
                                Err(e) => e,
                            }
                        } else {
                            Error::CapDenied
                        }
                    }
                }
            }
        }
    };
    if status == Error::CapDenied {
        obs_cap_check(sender, true);
    }
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_CAP_GRANT_SCOPED;
    reply.payload[4..8].copy_from_slice(&(status as u32).to_le_bytes());
    reply.payload[8..12].copy_from_slice(&(target_out as u32).to_le_bytes());
    let _ = syscall::ipc_send(sender, reply);
}

fn handle_cap_revoke_scoped(sender: usize, msg: &Message) {
    let raw = payload_bytes(msg);
    let mut touched = 0usize;
    let status = match decode_scoped_revoke_req(&raw) {
        Err(err) => err,
        Ok((target_in, rights, scope, exact_scope)) => {
            let target = if target_in == TARGET_CALLER_SHELL_U16 {
                resolve_caller_shell_pid(sender)
            } else {
                target_in as usize
            };
            let authorized = (sender == target)
                || ((is_shell_session(sender) || is_caps_command(sender))
                    && caller_can_manage_target(sender, target));
            if !authorized
                || target_in == TARGET_USER_U16
                || target <= NET_PID
                || target >= MAX_PROCS
            {
                Error::CapDenied
            } else if rights == 0 || (rights & !ALL_USER_CAP_MASK) != 0 {
                Error::InvalidArg
            } else {
                if (rights & BASE_CAP_MASK) != 0
                    && matches!(scope, GrantScope::Any | GrantScope::ServiceTag(_))
                {
                    let snap = unsafe { &mut (*SNAPSHOTS.0.get()).slots[target] };
                    if (snap.caps & (rights & BASE_CAP_MASK)) != 0 {
                        snap.caps &= !(rights & BASE_CAP_MASK);
                        touched += 1;
                    }
                }
                touched += unsafe {
                    (*GRANTS.0.get()).revoke(target as u16, rights, &scope, exact_scope)
                };
                Error::Success
            }
        }
    };
    if status == Error::CapDenied {
        obs_cap_check(sender, true);
    }
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_CAP_REVOKE_SCOPED;
    reply.payload[4..8].copy_from_slice(&(status as u32).to_le_bytes());
    reply.payload[8..12].copy_from_slice(&(touched as u32).to_le_bytes());
    let _ = syscall::ipc_send(sender, reply);
}

fn handle_cap_list_grants(sender: usize, msg: &Message) {
    let sub_op = msg.payload[1];
    let nth = msg.payload[2] as usize;
    let target_in = u16::from_le_bytes([msg.payload[4], msg.payload[5]]);
    let target = if target_in == 0 || target_in == TARGET_CALLER_SHELL_U16 {
        resolve_caller_shell_pid(sender)
    } else {
        target_in as usize
    };
    let mut reply = Message::new();
    if target == 0 || target >= MAX_PROCS {
        if sub_op == LIST_GRANTS_OP_ENTRY {
            encode_list_entry_reply(&mut reply.payload, Error::InvalidPid, None);
        } else {
            encode_list_principal_reply(
                &mut reply.payload,
                Error::InvalidPid,
                Principal::default(),
                0,
                0,
            );
        }
        let _ = syscall::ipc_send(sender, &reply);
        return;
    }
    let now = syscall::time();
    match sub_op {
        LIST_GRANTS_OP_PRINCIPAL => {
            let count = unsafe { (*GRANTS.0.get()).active_count_for(target as u16, now) }.min(255) as u8;
            encode_list_principal_reply(
                &mut reply.payload,
                Error::Success,
                principal_of(target),
                base_unscoped_caps_of(target),
                count,
            );
        }
        LIST_GRANTS_OP_ENTRY => {
            if let Some(g) = unsafe { (*GRANTS.0.get()).nth_active_for(target as u16, nth, now) } {
                let rem_ttl_ms = if g.deadline == u64::MAX {
                    u32::MAX
                } else {
                    let rem_ticks = g.deadline.saturating_sub(now);
                    (rem_ticks / 10_000).min(u32::MAX as u64 - 1) as u32
                };
                let info = ListedGrantInfo {
                    rights: g.rights,
                    max_depth: g.max_depth,
                    rem_ttl_ms,
                    scope: g.scope,
                };
                encode_list_entry_reply(&mut reply.payload, Error::Success, Some(&info));
            } else {
                encode_list_entry_reply(&mut reply.payload, Error::NotFound, None);
            }
        }
        _ => {
            encode_list_principal_reply(
                &mut reply.payload,
                Error::InvalidArg,
                Principal::default(),
                0,
                0,
            );
        }
    }
    let _ = syscall::ipc_send(sender, &reply);
}

fn payload_bytes(msg: &Message) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(i)) };
    }
    out
}

fn handle_cap_template(sender: usize, msg: &Message) {
    let raw = payload_bytes(msg);
    let sub_op = tmpl_sub_op(&raw);
    let mut reply = Message::new();

    if !is_shell_session(sender) && !is_caps_command(sender) {
        obs_cap_check(sender, true);
        if sub_op == TMPL_OP_GET {
            encode_tmpl_get_reply(&mut reply.payload, Error::CapDenied, 0, None);
        } else {
            reply.payload[0] = CMD_CAP_TEMPLATE;
            reply.payload[4..8].copy_from_slice(&(Error::CapDenied as u32).to_le_bytes());
            if sub_op == TMPL_OP_APPLY {
                if let Some((target_pid_in, _, _)) = decode_tmpl_apply_req(&raw) {
                    let resolved_pid = if target_pid_in == CAP_TARGET_CALLER_SHELL {
                        resolve_caller_shell_pid(sender) as u32
                    } else {
                        target_pid_in
                    };
                    reply.payload[12..16].copy_from_slice(&resolved_pid.to_le_bytes());
                }
            }
        }
        let _ = syscall::ipc_send(sender, &reply);
        return;
    }

    match sub_op {
        TMPL_OP_GET => {
            let idx = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]) as usize;
            let table = unsafe { &*TEMPLATES.0.get() };
            let total = table.len() as u8;
            match table.get(idx) {
                Some(t) => {
                    encode_tmpl_get_reply(&mut reply.payload, Error::Success, total, Some(t))
                }
                None => encode_tmpl_get_reply(&mut reply.payload, Error::NotFound, total, None),
            }
        }
        TMPL_OP_REGISTER => {
            reply.payload[0] = CMD_CAP_TEMPLATE;
            let status = if !caller_in_top_level_session(sender) {
                obs_cap_check(sender, true);
                Error::CapDenied
            } else {
                match decode_tmpl_register_req(&raw) {
                    Some(tmpl) => {
                        let max_ttl = unsafe { (&*POLICY.0.get()).policy.max_safe_ttl_ms };
                        match unsafe { (*TEMPLATES.0.get()).register(tmpl, max_ttl) } {
                            Ok(()) => {
                                save_persisted_policy();
                                audit_str("[service-pm][audit] template register ");
                                audit_bytes(tmpl.name_bytes());
                                audit_str(" caps=");
                                audit_hex8(tmpl.caps as usize);
                                audit_str(" ttl_ms=");
                                audit_dec(tmpl.ttl_ms as usize);
                                audit_str("\n");
                                Error::Success
                            }
                            Err(e) => e.to_error(),
                        }
                    }
                    None => Error::InvalidArg,
                }
            };
            reply.payload[4..8].copy_from_slice(&(status as u32).to_le_bytes());
        }
        TMPL_OP_APPLY => {
            reply.payload[0] = CMD_CAP_TEMPLATE;
            let (status, effective_caps, safe_deadline, resolved_pid) =
                match decode_tmpl_apply_req(&raw) {
                    Some((target_pid_in, name_buf, name_len)) => {
                        let target_pid = if target_pid_in == CAP_TARGET_CALLER_SHELL {
                            resolve_caller_shell_pid(sender) as u32
                        } else {
                            target_pid_in
                        };
                        let (st, ec, dl) = apply_template_to_pid(
                            sender,
                            target_pid,
                            &name_buf[..name_len as usize],
                        );
                        if st == Error::CapDenied {
                            obs_cap_check(sender, true);
                        }
                        (st, ec, dl, target_pid)
                    }
                    None => (Error::InvalidArg, 0, 0, 0),
                };
            reply.payload[4..8].copy_from_slice(&(status as u32).to_le_bytes());
            reply.payload[8..12].copy_from_slice(&effective_caps.to_le_bytes());
            reply.payload[12..16].copy_from_slice(&resolved_pid.to_le_bytes());
            reply.payload[16..24].copy_from_slice(&safe_deadline.to_le_bytes());
        }
        _ => {
            reply.payload[0] = CMD_CAP_TEMPLATE;
            reply.payload[4..8].copy_from_slice(&(Error::InvalidArg as u32).to_le_bytes());
        }
    }
    let _ = syscall::ipc_send(sender, &reply);
}

fn apply_template_to_pid(sender: usize, target_pid: u32, name: &[u8]) -> (Error, u32, u64) {
    if target_pid == CAP_TARGET_USER {
        return (Error::InvalidArg, 0, 0);
    }
    let target = target_pid as usize;
    if target <= NET_PID {
        return (Error::CapDenied, 0, 0);
    }
    if target >= MAX_PROCS {
        return (Error::InvalidPid, 0, 0);
    }
    if !is_shell_session(target) && syscall::proc_attention(target, 0).0 != Error::Success {
        return (Error::InvalidPid, 0, 0);
    }
    if process_package(target).is_some() {
        return (Error::CapDenied, 0, 0);
    }

    let tmpl = match unsafe { (&*TEMPLATES.0.get()).find(name) } {
        Some(t) => *t,
        None => return (Error::NotFound, 0, 0),
    };
    let policy = unsafe { (&*POLICY.0.get()).policy };
    if tmpl.validate(policy.max_safe_ttl_ms).is_err() {
        return (Error::InvalidArg, 0, 0);
    }

    let dynamic_bits = CAP_FS_READ | CAP_FS_WRITE | CAP_SAFE_ACCESS;

    if !caller_in_top_level_session(sender) {
        // ADR-T5：嵌套子会话仅允许对自身执行严格单调降权模板（不得新增任何当前未持有的全局权限位，亦不得抬升继承深度或签发 SAFE 租约）。
        if target != resolve_caller_shell_pid(sender) || (tmpl.caps & CAP_SAFE_ACCESS) != 0 {
            return (Error::CapDenied, 0, 0);
        }
        let mut held_unscoped = base_unscoped_caps_of(target) & BASE_CAP_MASK;
        for bit in [CAP_FS_READ, CAP_FS_WRITE] {
            if cap_query_scoped_impl(target, bit, &QueryScope::Any).0 == Error::Success {
                held_unscoped |= bit;
            }
        }
        let desired =
            (tmpl.caps & (policy.user_caps & BASE_CAP_MASK)) | (tmpl.caps & dynamic_bits);
        if (desired & !held_unscoped) != 0 {
            return (Error::CapDenied, 0, 0);
        }
        let base_caps = held_unscoped & desired & BASE_CAP_MASK;
        unsafe { (*SNAPSHOTS.0.get()).slots[target].caps = base_caps };
        let to_revoke = dynamic_bits & !desired;
        if to_revoke != 0 {
            cap_revoke_impl(target_pid, to_revoke);
        }
        let effective_caps = base_caps | (desired & dynamic_bits);
        audit_str("[service-pm][audit] template apply ");
        audit_bytes(tmpl.name_bytes());
        audit_str(" -> pid ");
        audit_dec(target);
        audit_str(" caps=");
        audit_hex8(effective_caps as usize);
        audit_str("\n");
        return (Error::Success, effective_caps, 0);
    }

    let needed_new = [CAP_FS_READ, CAP_FS_WRITE, CAP_SAFE_ACCESS]
        .into_iter()
        .filter(|&bit| (tmpl.caps & bit) != 0)
        .count();
    let free_now = unsafe { (&*GRANTS.0.get()).free_slots() };
    if free_now < needed_new {
        return (Error::NoFreeSlot, 0, 0);
    }

    let base_caps = tmpl.caps & (policy.user_caps & BASE_CAP_MASK);
    unsafe { (*SNAPSHOTS.0.get()).slots[target].caps = base_caps };

    let to_revoke = dynamic_bits & !tmpl.caps;
    if to_revoke != 0 {
        cap_revoke_impl(target_pid, to_revoke);
    }

    if (tmpl.caps & CAP_FS_READ) != 0 {
        assert!(cap_grant_impl(target, CAP_FS_READ, FS_GRANT_DEADLINE));
    }
    if (tmpl.caps & CAP_FS_WRITE) != 0 {
        assert!(cap_grant_impl(target, CAP_FS_WRITE, FS_GRANT_DEADLINE));
    }
    let safe_deadline = if (tmpl.caps & CAP_SAFE_ACCESS) != 0 {
        let dl = syscall::time().saturating_add(ms_to_ticks(tmpl.ttl_ms));
        assert!(cap_grant_impl(target, CAP_SAFE_ACCESS, dl));
        dl
    } else {
        0
    };

    let effective_caps = base_caps | (tmpl.caps & dynamic_bits);
    audit_str("[service-pm][audit] template apply ");
    audit_bytes(tmpl.name_bytes());
    audit_str(" -> pid ");
    audit_dec(target);
    audit_str(" caps=");
    audit_hex8(effective_caps as usize);
    audit_str("\n");
    (Error::Success, effective_caps, safe_deadline)
}

fn handle_system_policy(sender: usize) {
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_SYSTEM_POLICY;
    if !is_shell_session(sender) && !is_caps_command(sender) && !is_top_command(sender) {
        obs_cap_check(sender, true);
        reply.payload[4..8].copy_from_slice(&(Error::CapDenied as u32).to_le_bytes());
    } else {
        let policy = unsafe { (&*POLICY.0.get()).policy };
        reply.payload[4..8].copy_from_slice(&(Error::Success as u32).to_le_bytes());
        reply.payload[8..12].copy_from_slice(&policy.max_safe_ttl_ms.to_le_bytes());
        reply.payload[12..16].copy_from_slice(&policy.user_caps.to_le_bytes());
        reply.payload[16..20]
            .copy_from_slice(&u32::from(policy.allow_experimental).to_le_bytes());
    }
    let _ = syscall::ipc_send(sender, reply);
}

fn handle_system_ticket(sender: usize, msg: &Message) {
    let sys_op = payload_u32(msg, 4);
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_SYSTEM_TICKET;
    reply.payload[24..28].copy_from_slice(&sys_op.to_le_bytes());

    if !is_caps_command(sender) || !caller_in_top_level_session(sender) {
        obs_cap_check(sender, true);
        audit_str("[service-pm][audit] system_ticket denied sender=");
        audit_dec(sender);
        audit_str("\n");
        reply.payload[4..8].copy_from_slice(&(Error::CapDenied as u32).to_le_bytes());
        let _ = syscall::ipc_send(sender, reply);
        return;
    }

    let now = syscall::time();
    match unsafe { (*POLICY.0.get()).issue_ticket(sender as u32, sys_op, now) } {
        Ok((token_id, deadline_ticks)) => {
            reply.payload[4..8].copy_from_slice(&(Error::Success as u32).to_le_bytes());
            reply.payload[8..16].copy_from_slice(&token_id.to_le_bytes());
            reply.payload[16..24].copy_from_slice(&deadline_ticks.to_le_bytes());
        }
        Err(code) => {
            reply.payload[4..8].copy_from_slice(&code.to_le_bytes());
        }
    }
    let _ = syscall::ipc_send(sender, reply);
}

fn system_request_reply(sender: usize, status: u32, sys_op: u32, prev: u64, new_val: u64) {
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_SYSTEM_REQUEST;
    reply.payload[4..8].copy_from_slice(&status.to_le_bytes());
    reply.payload[8..12].copy_from_slice(&sys_op.to_le_bytes());
    reply.payload[16..24].copy_from_slice(&prev.to_le_bytes());
    reply.payload[24..32].copy_from_slice(&new_val.to_le_bytes());
    let _ = syscall::ipc_send(sender, reply);
}

fn handle_system_request(msg: &Message) {
    let sender = msg.sender as usize;
    let sys_op = payload_u32(msg, 4);
    let token_id = payload_u64(msg, 8);
    let arg1 = payload_u64(msg, 16);
    let arg2 = payload_u64(msg, 24);

    if !is_caps_command(sender) || !caller_in_top_level_session(sender) {
        obs_cap_check(sender, true);
        audit_str("[service-pm][audit] system_request denied sender=");
        audit_dec(sender);
        audit_str("\n");
        system_request_reply(sender, Error::CapDenied as u32, sys_op, 0, 0);
        return;
    }

    let now = syscall::time();
    if let Err(code) =
        unsafe { (*POLICY.0.get()).consume_ticket(sender as u32, sys_op, token_id, now) }
    {
        obs_cap_check(sender, true);
        audit_str("[service-pm][audit] system_request ticket rejected sender=");
        audit_dec(sender);
        audit_str(" op=");
        audit_dec(sys_op as usize);
        audit_str(" err=");
        audit_dec(code as usize);
        audit_str("\n");
        system_request_reply(sender, code, sys_op, 0, 0);
        return;
    }

    match sys_op {
        SYS_OP_SET_MAX_SAFE_TTL => {
            if arg1 > u32::MAX as u64 {
                system_request_reply(sender, Error::InvalidArg as u32, sys_op, 0, 0);
                return;
            }
            match unsafe { (*POLICY.0.get()).apply_max_safe_ttl(arg1 as u32) } {
                Ok(prev) => {
                    save_persisted_policy();
                    audit_str("[service-pm][audit] system max_safe_ttl_ms ");
                    audit_dec(prev as usize);
                    audit_str(" -> ");
                    audit_dec(arg1 as usize);
                    audit_str("\n");
                    system_request_reply(
                        sender,
                        Error::Success as u32,
                        sys_op,
                        prev as u64,
                        arg1,
                    );
                }
                Err(code) => system_request_reply(sender, code, sys_op, 0, 0),
            }
        }
        SYS_OP_SET_USER_CAPS => {
            if arg1 > u32::MAX as u64 {
                system_request_reply(sender, Error::InvalidArg as u32, sys_op, 0, 0);
                return;
            }
            match unsafe { (*POLICY.0.get()).apply_user_caps(arg1 as u32) } {
                Ok(prev) => {
                    save_persisted_policy();
                    audit_str("[service-pm][audit] system user_caps ");
                    audit_hex8(prev as usize);
                    audit_str(" -> ");
                    audit_hex8(arg1 as usize);
                    audit_str("\n");
                    system_request_reply(
                        sender,
                        Error::Success as u32,
                        sys_op,
                        prev as u64,
                        arg1,
                    );
                }
                Err(code) => system_request_reply(sender, code, sys_op, 0, 0),
            }
        }
        SYS_OP_SET_WS_QUOTA => {
            if arg1 >= MAX_WORKSPACES as u64 || arg2 == 0 || arg2 > u32::MAX as u64 {
                system_request_reply(sender, Error::InvalidArg as u32, sys_op, 0, 0);
                return;
            }
            match unsafe { (*POLICY.0.get()).apply_ws_quota(arg1 as u32, arg2 as u32) } {
                Ok(prev) => {
                    save_persisted_policy();
                    audit_str("[service-pm][audit] system ws_quota ws=");
                    audit_dec(arg1 as usize);
                    audit_str(" max_blocks=");
                    audit_dec(arg2 as usize);
                    audit_str("\n");
                    system_request_reply(
                        sender,
                        Error::Success as u32,
                        sys_op,
                        prev as u64,
                        arg2,
                    );
                }
                Err(code) => system_request_reply(sender, code, sys_op, 0, 0),
            }
        }
        SYS_OP_SET_EXPERIMENTAL => {
            if arg1 > 1 {
                system_request_reply(sender, Error::InvalidArg as u32, sys_op, 0, 0);
                return;
            }
            match unsafe { (*POLICY.0.get()).apply_allow_experimental(arg1 as u32) } {
                Ok(prev) => {
                    let enabled = arg1 != 0;
                    push_ip_experimental(enabled);
                    save_persisted_policy();
                    audit_str("[service-pm][audit] system allow_experimental ");
                    audit_str(if prev { "on" } else { "off" });
                    audit_str(" -> ");
                    audit_str(if enabled { "on" } else { "off" });
                    audit_str("\n");
                    system_request_reply(
                        sender,
                        Error::Success as u32,
                        sys_op,
                        u64::from(prev),
                        arg1,
                    );
                }
                Err(code) => system_request_reply(sender, code, sys_op, 0, 0),
            }
        }
        _ => {
            system_request_reply(sender, Error::InvalidArg as u32, sys_op, 0, 0);
        }
    }
}

// ---------------------------------------------------------------------------
// `/bin` 命令执行（CMD_EXEC）、`ps`、`run <pkg>`（含 WASM 与常驻网络自检）
// ---------------------------------------------------------------------------

fn handle_create(sender: usize, _req: &Message) {
    // ADR-T4 × ADR-T7：彻底封堵遗留裸物理地址 2MiB RWX `CMD_CREATE` 入口，所有用户与服务进程均须走 4KiB W^X PIE 装载轨。
    obs_cap_check(sender, true);
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_CREATE;
    reply.payload[4..8].copy_from_slice(&(Error::CapDenied as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&0u64.to_le_bytes());
    let _ = syscall::ipc_send(sender, reply);
}

fn handle_ps(sender: usize) {
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_PS;
    if !is_shell_session(sender) && !is_ps_or_top_command(sender) && !is_uptime_command(sender) {
        obs_cap_check(sender, true);
        reply.payload[4..8].copy_from_slice(&(Error::CapDenied as u32).to_le_bytes());
        let _ = syscall::ipc_send(sender, reply);
        return;
    }
    let quiet_ps = is_top_command(sender) || is_uptime_command(sender);
    const BASE_PROCS: &[(usize, &str)] = &[
        (0, "idle"),
        (PM_PID, "service-pm"),
        (MM_PID, "service-mm"),
        (IP_PID, "service-ipc-reg"),
        (ST_PID, "service-store"),
        (BLK_PID, "service-blk"),
        (VFS_PID, "service-vfs"),
        (ASM_PID, "service-assembler"),
        (NET_PID, "service-net"),
    ];
    let mut count = 0usize;
    for &(pid, name) in BASE_PROCS {
        if !quiet_ps {
            ps_row(pid, name, "running");
        }
        count += 1;
    }
    let caller_si = owner_session_idx(sender).unwrap_or(0);
    let (e_pid, e_name, j_app, j_name) = unsafe {
        let s = &(&*SESSIONS.0.get())[caller_si];
        if s.active {
            (s.fg_pid, s.fg_name, s.j_app_pid, s.j_app_name)
        } else {
            (0, 0, 0, 0)
        }
    };
    for pid in (NET_PID + 1)..MAX_PROCS {
        if syscall::proc_attention(pid, 0).0 != Error::Success {
            continue;
        }
        if !quiet_ps {
            let label = if let Some(jsi) = session_idx_by_j_app_pid(pid) {
                let jn = unsafe { (&*SESSIONS.0.get())[jsi].j_app_name };
                if jn != APP_PATH {
                    j_app_label(jn)
                } else {
                    let tag = unsafe { (*OBS.0.get())[pid].tag };
                    if tag != 0 { bin_label(tag) } else { "app" }
                }
            } else {
                let tag = unsafe { (*OBS.0.get())[pid].tag };
                if tag != 0 {
                    bin_label(tag)
                } else if let Some(fsi) = session_idx_by_fg_pid(pid) {
                    let fnm = unsafe { (&*SESSIONS.0.get())[fsi].fg_name };
                    if fnm != 0 { bin_label(fnm) } else { "app" }
                } else {
                    "app"
                }
            };
            ps_row(pid, label, "running");
        }
        count += 1;
    }

    reply.payload[4..8].copy_from_slice(&(Error::Success as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&(count as u64).to_le_bytes());
    reply.payload[16..20].copy_from_slice(&(e_pid as u32).to_le_bytes());
    reply.payload[20..24].copy_from_slice(&e_name.to_le_bytes());
    reply.payload[24..28].copy_from_slice(&(j_app as u32).to_le_bytes());
    reply.payload[28..32].copy_from_slice(&j_name.to_le_bytes());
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

/// S3：汇总微内核遥测（`SYSCALL_PROC_METRICS` / `SYSCALL_PROC_ATTENTION`）与 PM 观测计数（仅授权给活跃 Shell 会话、封存 `/bin/ps` 或 `/bin/top`）。
fn handle_proc_stats(sender: usize, msg: &Message) {
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    if !is_shell_session(sender) && !is_ps_or_top_command(sender) {
        obs_cap_check(sender, true);
        encode_proc_stats_reply(&mut reply.payload, Error::CapDenied, None);
        let _ = syscall::ipc_send(sender, reply);
        return;
    }
    let target_pid = payload_u32(msg, 4) as usize;
    if target_pid == 0 || target_pid >= MAX_PROCS {
        encode_proc_stats_reply(&mut reply.payload, Error::InvalidPid, None);
        let _ = syscall::ipc_send(sender, reply);
        return;
    }
    let mut kbuf = [0u64; 5];
    let (kerr, state_code) = syscall::proc_metrics(target_pid, kbuf.as_mut_ptr());
    if kerr != Error::Success {
        encode_proc_stats_reply(&mut reply.payload, kerr, None);
        let _ = syscall::ipc_send(sender, reply);
        return;
    }
    let (werr, eff_weight) = syscall::proc_attention(target_pid, 0);
    let weight = if werr == Error::Success {
        eff_weight.min(u16::MAX as usize) as u16
    } else {
        0
    };
    let ipc_sent = unsafe { core::ptr::read_volatile(&kbuf[0]) };
    let ipc_recv = unsafe { core::ptr::read_volatile(&kbuf[1]) };
    let ipc_bytes = unsafe { core::ptr::read_volatile(&kbuf[2]) };
    let syscalls = unsafe { core::ptr::read_volatile(&kbuf[3]) };
    let page_faults = unsafe { core::ptr::read_volatile(&kbuf[4]) };
    let o = unsafe { (*OBS.0.get())[target_pid] };
    let stats = ProcStats {
        syscalls: syscalls.min(u32::MAX as u64) as u32,
        ipc_sent: ipc_sent.min(u32::MAX as u64) as u32,
        ipc_recv: ipc_recv.min(u32::MAX as u64) as u32,
        ipc_bytes: ipc_bytes.min(u32::MAX as u64) as u32,
        page_faults: page_faults.min(u16::MAX as u64) as u16,
        stack_grows: o.stack_grows,
        cap_checks: o.cap_checks,
        cap_denials: o.cap_denials,
        mapped_pages: o.mapped_pages,
        state: state_code.min(u16::MAX as usize) as u16,
        weight,
    };
    encode_proc_stats_reply(&mut reply.payload, Error::Success, Some(&stats));
    let _ = syscall::ipc_send(sender, reply);
}

/// ADR-T7：查询指定存活进程的 PIE 随机装载基址、弹性栈状态与显式物理承诺页数（仅授权活跃 Shell 会话、封存 `/bin/ps` 或 `/bin/caps`）。
fn handle_proc_maps(sender: usize, msg: &Message) {
    if !is_shell_session(sender) && !is_ps_or_top_command(sender) && !is_caps_command(sender) {
        obs_cap_check(sender, true);
        let reply = unsafe { &mut *REPLY.0.get() };
        *reply = Message::new();
        encode_proc_maps_reply(&mut reply.payload, Error::CapDenied, None);
        let _ = syscall::ipc_send(sender, reply);
        return;
    }
    let target_pid = payload_u32(msg, 4) as usize;
    if target_pid == 0 || target_pid >= MAX_PROCS {
        let reply = unsafe { &mut *REPLY.0.get() };
        *reply = Message::new();
        encode_proc_maps_reply(&mut reply.payload, Error::InvalidPid, None);
        let _ = syscall::ipc_send(sender, reply);
        return;
    }
    if syscall::proc_attention(target_pid, 0).0 != Error::Success {
        let reply = unsafe { &mut *REPLY.0.get() };
        *reply = Message::new();
        encode_proc_maps_reply(&mut reply.payload, Error::InvalidPid, None);
        let _ = syscall::ipc_send(sender, reply);
        return;
    }
    let reserved_pages = mm_commit_query_proc(target_pid);
    let o = unsafe { (*OBS.0.get())[target_pid] };
    let info = ProcMapInfo {
        pie_base: o.pie_base,
        mapped_pages: o.mapped_pages,
        reserved_pages,
        stack_grows: o.stack_grows,
        tag: o.tag,
        entropy: o.entropy,
        is_pie: o.is_pie,
    };
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    encode_proc_maps_reply(&mut reply.payload, Error::Success, Some(&info));
    let _ = syscall::ipc_send(sender, reply);
}

/// ADR-T10：分页查询工作区活跃内核线程快照（`SYSCALL_THREAD(THREAD_OP_CTL, THREAD_CTL_GET_INFO)`，仅授权活跃 Shell 会话、封存 `/bin/ps`、`/bin/top` 或 `/bin/caps`）。
fn handle_thread_list(sender: usize, msg: &Message) {
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    if !is_shell_session(sender)
        && !is_ps_or_top_command(sender)
        && !is_caps_command(sender)
        && !is_fastfetch_command(sender)
    {
        obs_cap_check(sender, true);
        encode_thread_list_reply(&mut reply.payload, Error::CapDenied, &[], 0);
        let _ = syscall::ipc_send(sender, reply);
        return;
    }
    let start_tid = msg.payload[1] as usize;
    let filter_pid = msg.payload[2] as usize;
    if filter_pid >= MAX_PROCS {
        encode_thread_list_reply(&mut reply.payload, Error::InvalidPid, &[], 0);
        let _ = syscall::ipc_send(sender, reply);
        return;
    }
    let mut entries = [ThreadListEntry::default(); 2];
    let mut count = 0usize;
    let mut tid = start_tid.max(1).min(shared::MAX_THREADS);
    while tid < shared::MAX_THREADS && count < 2 {
        let (err, raw) = syscall::thread_ctl(tid, shared::THREAD_CTL_GET_INFO, 0);
        tid += 1;
        if err != Error::Success {
            continue;
        }
        let snap = shared::ThreadInfoSnap::unpack(raw as u64);
        if snap.state == shared::THREAD_STATE_FREE {
            continue;
        }
        let pid = snap.pid as usize;
        if filter_pid != 0 && pid != filter_pid {
            continue;
        }
        let proc_tag = if pid > 0 && pid < MAX_PROCS {
            unsafe { (*OBS.0.get())[pid].tag }
        } else {
            0
        };
        entries[count] = ThreadListEntry { snap, proc_tag };
        count += 1;
    }
    encode_thread_list_reply(
        &mut reply.payload,
        Error::Success,
        &entries[..count],
        tid.min(shared::MAX_THREADS) as u8,
    );
    let _ = syscall::ipc_send(sender, reply);
}

fn handle_exec(sender: usize, msg: &Message) {
    let Some(si) = session_idx_by_pid(sender) else {
        launch_reply(sender, CMD_EXEC, Error::CapDenied, 0);
        return;
    };
    let sess_va = shell_sess_pm_va(si);
    let path_len = payload_u32(msg, 4) as usize;
    let mut path_buf = [0u8; 128];
    let Some(path_bytes) = path_buf.get_mut(..path_len) else {
        launch_reply(sender, CMD_EXEC, Error::InvalidArg, 0);
        return;
    };
    for (i, byte) in path_bytes.iter_mut().enumerate() {
        *byte = vread8(sess_va + PATH_OFF + i);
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
    if argv_scan(sess_va, argv_off, argv_len).is_none() {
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
    let argv = unsafe { core::slice::from_raw_parts((sess_va + argv_off) as *const u8, argv_len) };
    let env = unsafe { core::slice::from_raw_parts((sess_va + env_off) as *const u8, env_len) };

    unsafe {
        let s = &mut (*SESSIONS.0.get())[si];
        s.fg_env_off = env_off;
        s.fg_env_len = env_len;
    }

    let flags = payload_u32(msg, 24);
    let depth = payload_u32(msg, 28) as usize;
    let context = Startup {
        argv,
        env,
        flags,
        stdin_len,
        stdin_pipe: 0,
        stdout_pipe: 0,
        package: None,
    };
    launch_path(si, sender, Some(depth), 0, path, context);
}

fn job_name_from_path(path: &str) -> ([u8; JOB_NAME_MAX], u8) {
    let base = path.rsplit('/').next().unwrap_or(path).as_bytes();
    let mut name = [0u8; JOB_NAME_MAX];
    let n = base.len().min(JOB_NAME_MAX);
    name[..n].copy_from_slice(&base[..n]);
    (name, n as u8)
}

fn maybe_reset_job_counter() {
    unsafe {
        if (&*JOBS.0.get()).iter().all(|j| !j.used) {
            *NEXT_JOB_ID.0.get() = 1;
        }
    }
}

fn alloc_job_id() -> u16 {
    unsafe {
        let cur = *NEXT_JOB_ID.0.get();
        let id = if cur == 0 || cur > u16::MAX as u32 {
            1
        } else {
            cur as u16
        };
        let next = if id == u16::MAX { 1 } else { (id + 1) as u32 };
        *NEXT_JOB_ID.0.get() = next;
        id
    }
}

fn send_bg_exec_reply(sender: usize, err: Error, pid: usize, job_id: u16) {
    let mut reply = Message::new();
    reply.payload[0] = CMD_EXEC_BG;
    reply.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    reply.payload[8..12].copy_from_slice(&(pid as u32).to_le_bytes());
    reply.payload[12..16].copy_from_slice(&(job_id as u32).to_le_bytes());
    let _ = syscall::ipc_send(sender, &reply);
}

fn send_wait_job_reply(sender: usize, err: Error, pid: usize, job_id: u16, status: u32) {
    let mut reply = Message::new();
    reply.payload[0] = CMD_WAIT_JOB;
    reply.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    reply.payload[8..12].copy_from_slice(&(pid as u32).to_le_bytes());
    reply.payload[12..16].copy_from_slice(&(job_id as u32).to_le_bytes());
    reply.payload[16..20].copy_from_slice(&status.to_le_bytes());
    let _ = syscall::ipc_send(sender, &reply);
}

fn send_kill_job_reply(sender: usize, err: Error, killed_pid: usize) {
    let mut reply = Message::new();
    reply.payload[0] = CMD_KILL_JOB;
    reply.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    reply.payload[8..12].copy_from_slice(&(killed_pid as u32).to_le_bytes());
    let _ = syscall::ipc_send(sender, &reply);
}

/// 统一读取原生 4KiB ELF64 PIE 镜像（优先零拷贝读共享 `system_image` 或包目录，回退 VFS 读取）。
/// 返回 `(tag, stage_block_hpa, elf_bytes, package)`；调用方负责释放非零 `stage_block_hpa`。
fn load_elf_image_for(
    sender: usize,
    path: &str,
) -> Result<(u32, usize, &'static [u8], Option<AppPackage>), Error> {
    if let Some(entry) = sealed_bin_app(path.as_bytes()) {
        let access = check_sealed_bin_exec_cap(sender, entry.tag);
        if access != Error::Success {
            return Err(access);
        }
        if let Some(bytes) =
            sos_services::system_image::boot_image().and_then(|img| img.find(entry.name))
        {
            if detect_format(path, bytes) == BinaryFormat::Elf64 {
                return Ok((entry.tag, 0, bytes, None));
            }
        }
    }
    if let Some(name) = path.strip_prefix("/pkg/") {
        let pkg = active_package(sender, name)?;
        return materialize_elf_pkg_for_load(pkg);
    }
    if let Some(pkg) = resolve_bin_action_package(sender, path)? {
        return materialize_elf_pkg_for_load(pkg);
    }
    let stage = try_mm_alloc(APP_VA_PM)?;
    let len = match fs_read_exec_image(APP_VA_PM, stage, path, sender) {
        Ok(n) => n,
        Err(err) => {
            let _ = mm_free(stage);
            return Err(err);
        }
    };
    let file = unsafe { core::slice::from_raw_parts((APP_VA_PM + DATA_OFF) as *const u8, len) };
    if detect_format(path, file) != BinaryFormat::Elf64 {
        let _ = mm_free(stage);
        return Err(Error::InvalidArg);
    }
    let tag = sealed_bin_app(path.as_bytes()).map_or(APP_PATH, |e| e.tag);
    Ok((tag, stage, file, None))
}

/// 后台 `&` 作业启动（`CMD_EXEC_BG`，仅限 `SHELL_PID`）：以 `WEIGHT_PROC_BG(50)` 异步启动 4KiB W^X PIE 并立即返回 `(pid, job_id)`。
fn handle_exec_bg(sender: usize, msg: &Message) {
    let Some(si) = session_idx_by_pid(sender) else {
        send_bg_exec_reply(sender, Error::CapDenied, 0, 0);
        return;
    };
    let sess_va = shell_sess_pm_va(si);
    // 最多允许 7 个并发活跃后台作业（保留 1 槽给前台作业）；若表满且存在已完成未回收的 Done 槽则回收最旧 Done 槽。
    let slot_idx = unsafe {
        let jobs = &mut *JOBS.0.get();
        let bg_used = jobs.iter().filter(|j| j.used && j.is_bg).count();
        if bg_used < MAX_JOBS - 1 {
            jobs.iter().position(|j| !j.used)
        } else {
            let evict = jobs
                .iter()
                .enumerate()
                .filter(|(_, j)| j.used && j.is_bg && j.state == JOB_STATE_DONE)
                .min_by_key(|(_, j)| j.job_id)
                .map(|(i, _)| i);
            if let Some(i) = evict {
                jobs[i] = JobEntry::EMPTY;
                Some(i)
            } else {
                None
            }
        }
    };
    let Some(slot_idx) = slot_idx else {
        send_bg_exec_reply(sender, Error::NoFreeSlot, 0, 0);
        return;
    };

    let path_len = payload_u32(msg, 4) as usize;
    let mut path_buf = [0u8; 128];
    let Some(path_bytes) = path_buf.get_mut(..path_len) else {
        send_bg_exec_reply(sender, Error::InvalidArg, 0, 0);
        return;
    };
    for (i, byte) in path_bytes.iter_mut().enumerate() {
        *byte = vread8(sess_va + PATH_OFF + i);
    }
    let Ok(path) = core::str::from_utf8(path_bytes) else {
        send_bg_exec_reply(sender, Error::InvalidArg, 0, 0);
        return;
    };
    if !path.starts_with('/') {
        send_bg_exec_reply(sender, Error::InvalidArg, 0, 0);
        return;
    }
    let argv_len = payload_u32(msg, 8) as usize;
    let argv_off = payload_u32(msg, 12) as usize;
    if argv_scan(sess_va, argv_off, argv_len).is_none() {
        send_bg_exec_reply(sender, Error::InvalidArg, 0, 0);
        return;
    }
    let env_len = payload_u32(msg, 16) as usize;
    let env_off = payload_u32(msg, 20) as usize;
    let stdin_len = u16::from_le_bytes(msg.payload[2..4].try_into().unwrap()) as usize;
    if stdin_len > stdin::CAPACITY || env_len > startup::ENV_SIZE || env_off + env_len > MEGAPAGE {
        send_bg_exec_reply(sender, Error::InvalidArg, 0, 0);
        return;
    }
    let argv = unsafe { core::slice::from_raw_parts((sess_va + argv_off) as *const u8, argv_len) };
    let env = unsafe { core::slice::from_raw_parts((sess_va + env_off) as *const u8, env_len) };
    let flags = payload_u32(msg, 24) & !stdout::CAPTURE;

    let (tag, stage, elf_bytes, package) = match load_elf_image_for(sender, path) {
        Ok(v) => v,
        Err(err) => {
            send_bg_exec_reply(sender, err, 0, 0);
            return;
        }
    };
    if tag == TAG_RUN {
        free_elf_stage(stage);
        send_bg_exec_reply(sender, Error::InvalidArg, 0, 0);
        return;
    }

    let context = Startup {
        argv,
        env,
        flags,
        stdin_len,
        stdin_pipe: 0,
        stdout_pipe: 0,
        package,
    };
    let (err, pid) =
        launch_elf_4k_wx_weighted(si, sender, stage, elf_bytes, context, tag, WEIGHT_PROC_BG);
    if err != Error::Success || pid == 0 {
        send_bg_exec_reply(
            sender,
            if err == Error::Success {
                Error::NoFreeSlot
            } else {
                err
            },
            0,
            0,
        );
        return;
    }

    let job_id = alloc_job_id();
    let (name, name_len) = job_name_from_path(path);
    unsafe {
        (*JOBS.0.get())[slot_idx] = JobEntry {
            used: true,
            owner_shell_pid: sender,
            job_id,
            pid,
            is_bg: true,
            waiting_fg_reply: false,
            state: JOB_STATE_RUNNING,
            exit_status: 0,
            name_len,
            name,
        };
    }
    send_bg_exec_reply(sender, Error::Success, pid, job_id);
}

/// 查询或回收当前会话后台作业表（`CMD_LIST_JOBS`，仅限活跃 `ShellSession`）。
fn handle_list_jobs(sender: usize, msg: &Message) {
    let mut reply = Message::new();
    if !is_shell_session(sender) {
        obs_cap_check(sender, true);
        encode_job_info_reply(&mut reply.payload, Error::CapDenied, None);
        let _ = syscall::ipc_send(sender, &reply);
        return;
    }
    let op = msg.payload[1];
    match op {
        LIST_JOBS_OP_GET => {
            let idx = msg.payload[2] as usize;
            let entry = if idx < MAX_JOBS {
                unsafe { (&*JOBS.0.get())[idx] }
            } else {
                JobEntry::EMPTY
            };
            if entry.used && entry.owner_shell_pid == sender {
                let info = entry.to_info();
                encode_job_info_reply(&mut reply.payload, Error::Success, Some(&info));
            } else {
                encode_job_info_reply(&mut reply.payload, Error::NotFound, None);
            }
        }
        LIST_JOBS_OP_REAP => {
            let mut reaped = 0u32;
            unsafe {
                for j in (&mut *JOBS.0.get()).iter_mut() {
                    if j.used && j.owner_shell_pid == sender && j.state == JOB_STATE_DONE {
                        *j = JobEntry::EMPTY;
                        reaped += 1;
                    }
                }
            }
            maybe_reset_job_counter();
            reply.payload[0] = CMD_LIST_JOBS;
            reply.payload[1] = Error::Success as u8;
            reply.payload[4..8].copy_from_slice(&reaped.to_le_bytes());
        }
        _ => {
            encode_job_info_reply(&mut reply.payload, Error::InvalidArg, None);
        }
    }
    let _ = syscall::ipc_send(sender, &reply);
}

/// 将当前会话指定（或最新）后台作业提升至前台等待（`CMD_WAIT_JOB`，`fg [job_id]`，仅限活跃 `ShellSession`）。
fn handle_wait_job(sender: usize, msg: &Message) {
    let Some(si) = session_idx_by_pid(sender) else {
        obs_cap_check(sender, true);
        send_wait_job_reply(sender, Error::CapDenied, 0, 0, 0);
        return;
    };
    let req_id = payload_u32(msg, 4);
    let found_idx = unsafe {
        let jobs = &*JOBS.0.get();
        if req_id != 0 {
            jobs.iter()
                .position(|j| j.used && j.owner_shell_pid == sender && j.job_id as u32 == req_id)
        } else {
            jobs.iter()
                .enumerate()
                .filter(|(_, j)| {
                    j.used && j.owner_shell_pid == sender && j.state == JOB_STATE_RUNNING
                })
                .max_by_key(|(_, j)| j.job_id)
                .or_else(|| {
                    jobs.iter()
                        .enumerate()
                        .filter(|(_, j)| j.used && j.owner_shell_pid == sender)
                        .max_by_key(|(_, j)| j.job_id)
                })
                .map(|(i, _)| i)
        }
    };
    let Some(idx) = found_idx else {
        send_wait_job_reply(sender, Error::NotFound, 0, 0, 0);
        return;
    };
    let entry = unsafe { (*JOBS.0.get())[idx] };
    if entry.state == JOB_STATE_DONE {
        unsafe { (*JOBS.0.get())[idx] = JobEntry::EMPTY };
        maybe_reset_job_counter();
        publish_last_status(si, entry.exit_status);
        send_wait_job_reply(
            sender,
            Error::Success,
            entry.pid,
            entry.job_id,
            entry.exit_status,
        );
        return;
    }
    let target_weight = if is_shell_session(entry.pid) {
        WEIGHT_SUBSHELL
    } else {
        WEIGHT_PROC_FG as usize
    };
    let _ = syscall::proc_attention(entry.pid, target_weight);
    unsafe {
        let j = &mut (*JOBS.0.get())[idx];
        j.is_bg = false;
        j.waiting_fg_reply = true;
    }
}

/// 按 PID 或 `%job_id` 中止非系统用户进程（`CMD_KILL_JOB`，仅限活跃 `ShellSession` 或 `/bin/kill`）。
/// 严禁中止任何系统服务（`0..=NET_PID`）或顶层登录 Shell（槽位 0）。
fn handle_kill_job(sender: usize, msg: &Message) {
    if !is_shell_session(sender) && !is_kill_command(sender) {
        obs_cap_check(sender, true);
        send_kill_job_reply(sender, Error::CapDenied, 0);
        return;
    }
    let caller_shell = resolve_caller_shell_pid(sender);
    let kind = msg.payload[1];
    let target_id = payload_u32(msg, 4);
    let target_pid = match kind {
        KILL_TARGET_PID => target_id as usize,
        KILL_TARGET_JOB => {
            let is_top = caller_in_top_level_session(sender);
            let found = unsafe {
                let jobs = &*JOBS.0.get();
                jobs.iter()
                    .find(|j| {
                        j.used && j.owner_shell_pid == caller_shell && j.job_id as u32 == target_id
                    })
                    .or_else(|| {
                        is_top.then(|| {
                            jobs.iter().find(|j| j.used && j.job_id as u32 == target_id)
                        })?
                    })
                    .copied()
            };
            let Some(job) = found else {
                send_kill_job_reply(sender, Error::NotFound, 0);
                return;
            };
            if job.state != JOB_STATE_RUNNING {
                send_kill_job_reply(sender, Error::InvalidPid, 0);
                return;
            }
            job.pid
        }
        _ => {
            send_kill_job_reply(sender, Error::InvalidArg, 0);
            return;
        }
    };

    if target_pid <= NET_PID || target_pid == top_shell_pid() {
        obs_cap_check(sender, true);
        send_kill_job_reply(sender, Error::CapDenied, 0);
        return;
    }
    if target_pid >= MAX_PROCS {
        send_kill_job_reply(sender, Error::InvalidPid, 0);
        return;
    }
    if target_pid == sender || target_pid == caller_shell {
        send_kill_job_reply(sender, Error::InvalidArg, 0);
        return;
    }
    if !caller_can_manage_target(sender, target_pid) {
        obs_cap_check(sender, true);
        send_kill_job_reply(sender, Error::CapDenied, 0);
        return;
    }
    if syscall::proc_attention(target_pid, 0).0 != Error::Success {
        send_kill_job_reply(sender, Error::InvalidPid, 0);
        return;
    }

    // 若被杀目标自身是某个嵌套子 Shell 会话，先递归清理其后代与 2MiB w_hpa。
    if let Some(child_si) = session_idx_by_pid(target_pid) {
        teardown_shell_session_children(child_si);
        let cs = unsafe {
            core::mem::replace(&mut (*SESSIONS.0.get())[child_si], ShellSession::EMPTY)
        };
        if !cs.is_top_level && cs.w_hpa != 0 {
            let _ = mm_free(cs.w_hpa);
        }
    }

    let _ = syscall::watch(target_pid, WATCH_OP_CLEAR as usize);
    let abort_err = syscall::process_abort(target_pid);
    if abort_err != Error::Success {
        send_kill_job_reply(sender, abort_err, 0);
        return;
    }
    release_process_resources(target_pid);

    // 同步更新作业表 / 活跃管道 / 前台命令跟踪状态。
    let fg_replied = unsafe {
        let jobs = &mut *JOBS.0.get();
        let mut out = None;
        for j in jobs.iter_mut() {
            if j.used && j.pid == target_pid && j.state == JOB_STATE_RUNNING {
                if j.waiting_fg_reply {
                    let info = (j.owner_shell_pid, j.job_id);
                    *j = JobEntry::EMPTY;
                    out = Some(info);
                } else {
                    j.state = JOB_STATE_DONE;
                    j.exit_status = EXIT_STATUS_SIGKILL;
                }
                break;
            }
        }
        out
    };
    if let Some((owner_pid, jid)) = fg_replied {
        maybe_reset_job_counter();
        if let Some(si) = session_idx_by_pid(owner_pid) {
            publish_last_status(si, EXIT_STATUS_SIGKILL);
        }
        send_wait_job_reply(
            owner_pid,
            Error::Success,
            target_pid,
            jid,
            EXIT_STATUS_SIGKILL,
        );
    }

    if let Some((psi, stage_idx)) = session_idx_by_pipe_pid(target_pid) {
        let (owner_pid, pipe_done) = unsafe {
            let s = &mut (*SESSIONS.0.get())[psi];
            let p = &mut s.active_pipeline;
            p.alive[stage_idx] = false;
            if stage_idx + 1 == p.count {
                p.last_status = EXIT_STATUS_SIGKILL;
            }
            let finished = if (0..p.count).all(|i| !p.alive[i]) {
                p.active = false;
                Some((p.last_pid, p.last_status))
            } else {
                None
            };
            (s.pid, finished)
        };
        if let Some((last_pid, last_status)) = pipe_done {
            publish_last_status(psi, last_status);
            let _ = syscall::ipc_send(
                owner_pid,
                &launch_result(CMD_PIPE_GO, Error::Success, last_pid, last_status),
            );
        }
    }

    if let Some(fsi) = session_idx_by_fg_pid(target_pid) {
        publish_last_status(fsi, EXIT_STATUS_SIGKILL);
        exec_freed(fsi);
    } else if let Some(jsi) = session_idx_by_j_app_pid(target_pid) {
        j_app_freed(jsi, EXIT_STATUS_SIGKILL);
    }

    send_kill_job_reply(sender, Error::Success, target_pid);
}

fn abort_pipe_staging() {
    unsafe {
        let st = &mut *PIPE_STAGING.0.get();
        if st.active {
            for i in 0..st.staged {
                let pid = st.stages[i].pid;
                if pid != 0 {
                    abort_suspended_elf(pid, 0);
                }
                st.stages[i] = StagedPipeStage::EMPTY;
            }
        }
        st.active = false;
        st.owner_shell_pid = 0;
        st.total = 0;
        st.staged = 0;
    }
}

fn abort_pipe_staging_for(owner_pid: usize) {
    let matches = unsafe {
        let st = &*PIPE_STAGING.0.get();
        st.active && st.owner_shell_pid == owner_pid
    };
    if matches {
        abort_pipe_staging();
    }
}

/// 分阶段装载并发内核流式管道的单个 4KiB W^X PIE 阶段（`CMD_PIPE_STAGE`，仅限活跃 `ShellSession`）。
fn handle_pipe_stage(sender: usize, msg: &Message) {
    let Some(sess_idx) = session_idx_by_pid(sender) else {
        launch_reply(sender, CMD_PIPE_STAGE, Error::CapDenied, 0);
        return;
    };
    let sess_va = shell_sess_pm_va(sess_idx);
    let si = msg.payload[1] as usize;
    let total = msg.payload[2] as usize;
    if !(2..=PIPE_STAGES_MAX).contains(&total) || si >= total {
        abort_pipe_staging_for(sender);
        launch_reply(sender, CMD_PIPE_STAGE, Error::InvalidArg, 0);
        return;
    }
    if si == 0 {
        // 若另一个存活 Shell 会话正处于多级管道瞬时装配窗口中，绝不踩踏对方状态，返回 InvalidArg 使本会话透明回落顺序管道。
        let busy_by_other = unsafe {
            let st = &*PIPE_STAGING.0.get();
            st.active
                && st.owner_shell_pid != sender
                && session_idx_by_pid(st.owner_shell_pid).is_some()
        };
        if busy_by_other {
            launch_reply(sender, CMD_PIPE_STAGE, Error::InvalidArg, 0);
            return;
        }
        abort_pipe_staging();
        unsafe {
            let st = &mut *PIPE_STAGING.0.get();
            st.active = true;
            st.owner_shell_pid = sender;
            st.total = total;
            st.staged = 0;
        }
    } else {
        let valid = unsafe {
            let st = &*PIPE_STAGING.0.get();
            st.active && st.owner_shell_pid == sender && st.total == total && st.staged == si
        };
        if !valid {
            abort_pipe_staging_for(sender);
            launch_reply(sender, CMD_PIPE_STAGE, Error::InvalidArg, 0);
            return;
        }
    }

    let path_len = payload_u32(msg, 4) as usize;
    let mut path_buf = [0u8; 128];
    let Some(path_bytes) = path_buf.get_mut(..path_len) else {
        abort_pipe_staging_for(sender);
        launch_reply(sender, CMD_PIPE_STAGE, Error::InvalidArg, 0);
        return;
    };
    for (i, byte) in path_bytes.iter_mut().enumerate() {
        *byte = vread8(sess_va + PATH_OFF + i);
    }
    let Ok(path) = core::str::from_utf8(path_bytes) else {
        abort_pipe_staging_for(sender);
        launch_reply(sender, CMD_PIPE_STAGE, Error::InvalidArg, 0);
        return;
    };
    if !path.starts_with('/') {
        abort_pipe_staging_for(sender);
        launch_reply(sender, CMD_PIPE_STAGE, Error::InvalidArg, 0);
        return;
    }
    let argv_len = payload_u32(msg, 8) as usize;
    let argv_off = payload_u32(msg, 12) as usize;
    if argv_len > ARGV_MAX || argv_scan(sess_va, argv_off, argv_len).is_none() {
        abort_pipe_staging_for(sender);
        launch_reply(sender, CMD_PIPE_STAGE, Error::InvalidArg, 0);
        return;
    }
    let flags = payload_u32(msg, 24);
    let stdin_len = payload_u32(msg, 28) as usize;
    if stdin_len > stdin::CAPACITY {
        abort_pipe_staging_for(sender);
        launch_reply(sender, CMD_PIPE_STAGE, Error::InvalidArg, 0);
        return;
    }

    let (tag, stage_block, elf_bytes, package) = match load_elf_image_for(sender, path) {
        Ok(v) => v,
        Err(err) => {
            abort_pipe_staging_for(sender);
            launch_reply(sender, CMD_PIPE_STAGE, err, 0);
            return;
        }
    };
    if tag == TAG_RUN {
        free_elf_stage(stage_block);
        abort_pipe_staging_for(sender);
        launch_reply(sender, CMD_PIPE_STAGE, Error::InvalidArg, 0);
        return;
    }

    let stage_stdin_len = if si == 0 { stdin_len } else { 0 };
    let capture = si + 1 == total && (flags & stdout::CAPTURE) != 0;
    let input = stdin::NATIVE_VA..stdin::NATIVE_VA + stage_stdin_len;
    let output_span = stdout::NATIVE_VA..stdout::NATIVE_VA + stdout::PAGES * ELF_PAGE_SIZE;
    let pie_base = next_pie_load_base(u64::from(tag) ^ ((si as u64) << 16) ^ (sender as u64));
    let plan = match ElfPlan::parse(elf_bytes, pie_base) {
        Ok(p)
            if !p.pages().iter().any(|page| {
                page.va == startup::NATIVE_VA
                    || (USER_STACK_GUARD_VA..USER_STACK_TOP_VA).contains(&page.va)
                    || input.contains(&page.va)
                    || (capture && output_span.contains(&page.va))
            }) =>
        {
            p
        }
        _ => {
            free_elf_stage(stage_block);
            abort_pipe_staging_for(sender);
            launch_reply(sender, CMD_PIPE_STAGE, Error::InvalidArg, 0);
            return;
        }
    };

    let (cerr, pid) = create_app(sender, 0, 0, plan.entry_va, package);
    if cerr != Error::Success || pid == 0 {
        free_elf_stage(stage_block);
        abort_pipe_staging_for(sender);
        launch_reply(
            sender,
            CMD_PIPE_STAGE,
            if cerr == Error::Success {
                Error::NoFreeSlot
            } else {
                cerr
            },
            0,
        );
        return;
    }
    let commit_err = mm_commit_set(pid, ELASTIC_STACK_RESERVE_PAGES);
    if commit_err != Error::Success {
        abort_suspended_elf(pid, stage_block);
        abort_pipe_staging_for(sender);
        launch_reply(sender, CMD_PIPE_STAGE, commit_err, 0);
        return;
    }

    let mut page_buf = [0u8; ELF_PAGE_SIZE];
    for spec in plan.pages() {
        if plan.fill_page(elf_bytes, spec.va, &mut page_buf).is_err() {
            abort_suspended_elf(pid, stage_block);
            abort_pipe_staging_for(sender);
            launch_reply(sender, CMD_PIPE_STAGE, Error::InvalidArg, 0);
            return;
        }
        let Some(page_gpa) = mm_alloc_page(pid, spec.va, PAGE_SCRATCH_VA_PM) else {
            abort_suspended_elf(pid, stage_block);
            abort_pipe_staging_for(sender);
            launch_reply(sender, CMD_PIPE_STAGE, Error::NoFreeSlot, 0);
            return;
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
            abort_suspended_elf(pid, stage_block);
            abort_pipe_staging_for(sender);
            launch_reply(sender, CMD_PIPE_STAGE, Error::InvalidArg, 0);
            return;
        }
    }

    for i in 0..INITIAL_STACK_PAGES {
        let sva = STACK_BOTTOM_VA + i * ELF_PAGE_SIZE;
        let Some(sgpa) = mm_alloc_page(pid, sva, 0) else {
            abort_suspended_elf(pid, stage_block);
            abort_pipe_staging_for(sender);
            launch_reply(sender, CMD_PIPE_STAGE, Error::NoFreeSlot, 0);
            return;
        };
        if syscall::map_page(pid, sva, sgpa, PAGE_PERM_RW) != Error::Success {
            abort_suspended_elf(pid, stage_block);
            abort_pipe_staging_for(sender);
            launch_reply(sender, CMD_PIPE_STAGE, Error::InvalidArg, 0);
            return;
        }
    }

    free_elf_stage(stage_block);

    unsafe {
        let st = &mut *PIPE_STAGING.0.get();
        let entry = &mut st.stages[si];
        entry.pid = pid;
        entry.tag = tag;
        entry.pie_base = pie_base;
        entry.entry_va = plan.entry_va;
        entry.base_pages = plan.pages().len() + INITIAL_STACK_PAGES + 1;
        entry.flags = flags;
        entry.stdin_len = stage_stdin_len;
        entry.argv_len = argv_len;
        for i in 0..argv_len {
            entry.argv[i] = vread8(sess_va + argv_off + i);
        }
        st.staged = si + 1;
    }

    launch_reply(sender, CMD_PIPE_STAGE, Error::Success, pid);
}

/// 绑定 `N-1` 条微内核 4KiB 流式环形管道并原子并发启动全部管道阶段（`CMD_PIPE_GO`，仅限活跃 `ShellSession`）。
fn handle_pipe_go(sender: usize, msg: &Message) {
    let Some(sess_idx) = session_idx_by_pid(sender) else {
        launch_reply(sender, CMD_PIPE_GO, Error::CapDenied, 0);
        return;
    };
    let sess_va = shell_sess_pm_va(sess_idx);
    let req_total = msg.payload[1] as usize;
    let env_len = payload_u32(msg, 4) as usize;
    let env_off = payload_u32(msg, 8) as usize;
    let valid = unsafe {
        let st = &*PIPE_STAGING.0.get();
        st.active
            && st.owner_shell_pid == sender
            && st.total == req_total
            && st.staged == st.total
            && (2..=PIPE_STAGES_MAX).contains(&st.total)
    };
    if !valid || env_len > startup::ENV_SIZE || env_off + env_len > MEGAPAGE {
        abort_pipe_staging_for(sender);
        launch_reply(sender, CMD_PIPE_GO, Error::InvalidArg, 0);
        return;
    }
    let env = unsafe { core::slice::from_raw_parts((sess_va + env_off) as *const u8, env_len) };

    let total = req_total;
    let mut pipe_ids = [0u32; PIPE_STAGES_MAX];
    for i in 0..(total - 1) {
        let (writer, reader) = unsafe {
            let st = &*PIPE_STAGING.0.get();
            (st.stages[i].pid, st.stages[i + 1].pid)
        };
        let (perr, pipe_id) = syscall::pipe_create(reader, writer);
        if perr != Error::Success || pipe_id == 0 {
            abort_pipe_staging_for(sender);
            launch_reply(
                sender,
                CMD_PIPE_GO,
                if perr == Error::Success {
                    Error::NoFreeSlot
                } else {
                    perr
                },
                0,
            );
            return;
        }
        pipe_ids[i] = pipe_id as u32;
    }

    let mut pids = [0usize; PIPE_STAGES_MAX];
    let mut entry_vas = [0usize; PIPE_STAGES_MAX];
    for i in 0..total {
        let (pid, tag, pie_base, entry_va, base_pages, flags, stdin_len, argv_len) = unsafe {
            let s = &(&*PIPE_STAGING.0.get()).stages[i];
            (
                s.pid,
                s.tag,
                s.pie_base,
                s.entry_va,
                s.base_pages,
                s.flags,
                s.stdin_len,
                s.argv_len,
            )
        };
        let argv = unsafe { &(&*PIPE_STAGING.0.get()).stages[i].argv[..argv_len] };
        let stdin_pipe = if i > 0 { pipe_ids[i - 1] } else { 0 };
        let stdout_pipe = if i + 1 < total { pipe_ids[i] } else { 0 };
        let capture = i + 1 == total && (flags & stdout::CAPTURE) != 0;
        let stage_flags = if i + 1 == total {
            flags
        } else {
            flags & !stdout::CAPTURE
        };

        let Some(argv_gpa) = mm_alloc_page(pid, startup::NATIVE_VA, PAGE_SCRATCH_VA_PM) else {
            abort_pipe_staging_for(sender);
            launch_reply(sender, CMD_PIPE_GO, Error::NoFreeSlot, 0);
            return;
        };
        let ctx = Startup {
            argv,
            env,
            flags: stage_flags,
            stdin_len,
            stdin_pipe,
            stdout_pipe,
            package: None,
        };
        ctx.write_to(PAGE_SCRATCH_VA_PM);
        vwrite32(PAGE_SCRATCH_VA_PM + stdout::STARTUP_FLAGS_OFF, stage_flags);
        vwrite32(PAGE_SCRATCH_VA_PM + stdin::STARTUP_LEN_OFF, stdin_len as u32);
        vwrite32(PAGE_SCRATCH_VA_PM + startup::STDIN_PIPE_OFF, stdin_pipe);
        vwrite32(PAGE_SCRATCH_VA_PM + startup::STDOUT_PIPE_OFF, stdout_pipe);
        let _ = syscall::unmap_page(PM_PID, PAGE_SCRATCH_VA_PM);
        if syscall::map_page(pid, startup::NATIVE_VA, argv_gpa, PAGE_PERM_R) != Error::Success {
            abort_pipe_staging_for(sender);
            launch_reply(sender, CMD_PIPE_GO, Error::InvalidArg, 0);
            return;
        }
        let merr = map_elf_stdio(sess_idx, pid, stdin_len, capture, false);
        if merr != Error::Success {
            abort_pipe_staging_for(sender);
            launch_reply(sender, CMD_PIPE_GO, merr, 0);
            return;
        }
        let werr = syscall::watch(pid, WATCH_OP_REGISTER as usize);
        if werr != Error::Success {
            abort_pipe_staging_for(sender);
            launch_reply(sender, CMD_PIPE_GO, werr, 0);
            return;
        }
        let stdio_pages =
            stdin_len.div_ceil(ELF_PAGE_SIZE) + if capture { stdout::PAGES } else { 0 };
        obs_init_pie_at(
            pid,
            base_pages + stdio_pages,
            pie_base,
            aslr_entropy_code(),
        );
        obs_set_tag(pid, tag);
        let _ = syscall::proc_attention(pid, WEIGHT_PROC_FG as usize);
        pids[i] = pid;
        entry_vas[i] = entry_va;
    }

    // 提交活跃并发管道并清理 staging 状态，随后同时启动全部 N 个阶段。
    unsafe {
        let st = &mut *PIPE_STAGING.0.get();
        st.active = false;
        st.owner_shell_pid = 0;
        st.total = 0;
        st.staged = 0;

        let ap = &mut (*SESSIONS.0.get())[sess_idx].active_pipeline;
        ap.active = true;
        ap.count = total;
        ap.pids = pids;
        ap.alive = [false; PIPE_STAGES_MAX];
        for i in 0..total {
            ap.alive[i] = true;
        }
        ap.last_status = 0;
        ap.last_pid = pids[total - 1];
    }

    for i in 0..total {
        let _ = syscall::process_start(pids[i], entry_vas[i], STACK_TOP_VA);
    }
}

fn launch_flat(si: usize, sender: usize, tag: u32, img_hpa: usize, context: Startup<'_>) {
    // 平铺命令的 argv 与启动页使用同一指针基址，环境位于旧镜像的独立偏移。
    context.write_at(APP_VA_PM + ARGV_OFF, APP_VA_PM + ENV_OFF);
    let flags = context.flags;
    let exec_va = shell_sess_exec_va(si);

    let w_hpa = match try_mm_alloc(exec_va) {
        Ok(hpa) => hpa,
        Err(err) => {
            let _ = mm_free(img_hpa);
            launch_reply(sender, CMD_EXEC, err, 0);
            return;
        }
    };
    unsafe {
        core::ptr::write_volatile((exec_va + STDOUT_OFF) as *mut u32, 0);
        core::ptr::write_volatile((exec_va + STDOUT_OFF + 4) as *mut u32, 0);
        core::ptr::write_volatile((exec_va + STDOUT_OFF + 8) as *mut u32, 0);
        if flags & EXEC_FLAG_CAPTURE != 0 {
            core::ptr::write_volatile((exec_va + STDOUT_OFF) as *mut u32, 1);
        }
    }

    let renew = || cap_grant_impl(PM_PID, CAP_FS_READ, FS_GRANT_DEADLINE);
    let (cerr, pid) = if tag == TAG_RUN || renew() {
        create_app(sender, img_hpa, MEGAPAGE, IMAGE_VA, None)
    } else {
        (Error::NoFreeSlot, 0)
    };
    if cerr != Error::Success || pid == 0 {
        let _ = mm_free(w_hpa);
        let _ = mm_free(img_hpa);
        let err = if cerr == Error::Success {
            Error::NoFreeSlot
        } else {
            cerr
        };
        launch_reply(sender, CMD_EXEC, err, 0);
        return;
    }
    assert_ok(
        syscall::map_block(pid, sos_services::bin_protocol::APP_W_VA, w_hpa, PERM_RW),
        "exec W map",
    );
    mm_bind_lease(w_hpa, pid, sos_services::bin_protocol::APP_W_VA);
    obs_reset(pid);
    obs_set_tag(pid, tag);
    assert_ok(syscall::watch(pid, WATCH_OP_REGISTER as usize), "exec watch");

    unsafe {
        let s = &mut (*SESSIONS.0.get())[si];
        s.fg_pid = pid;
        s.fg_img_hpa = img_hpa;
        s.fg_w_hpa = w_hpa;
        s.fg_name = tag;
        s.fg_native = false;
        s.fg_flags = flags;
        s.fg_stdin_len = context.stdin_len;
    }
    assert_ok(exec_send_go(pid, w_hpa, flags), "exec GO");

    launch_reply(sender, CMD_EXEC, Error::Success, pid);
}

fn handle_run(sender: usize, msg: &Message) {
    let Some(si) = session_idx_by_fg_pid(sender) else {
        launch_reply(sender, CMD_RUN, Error::CapDenied, 0);
        return;
    };
    let (fg_name, flags, stdin_len, j_app_cur, shell_w, exec_w, exec_pid) = unsafe {
        let s = &(&*SESSIONS.0.get())[si];
        (
            s.fg_name,
            s.fg_flags,
            s.fg_stdin_len,
            s.j_app_pid,
            s.w_hpa,
            s.fg_w_hpa,
            s.fg_pid,
        )
    };
    if fg_name != TAG_RUN {
        launch_reply(sender, CMD_RUN, Error::CapDenied, 0);
        return;
    }
    let name = payload_u32(msg, 4);
    let argv_len = payload_u32(msg, 8) as usize;
    let argv_off = payload_u32(msg, 12) as usize;
    let argv_src = payload_u64(msg, 16) as usize;

    // Special dual-track / resident service targets: `run wasm` and `run net`.
    if name == APP_WASM {
        let result = run_wasm_on_demand(si, sender, argv_src, flags, stdin_len);
        reply_wasm(si, sender, CMD_RUN, result);
        return;
    }
    if name == APP_NET {
        match run_net_on_demand() {
            Ok(pid) => launch_reply(sender, CMD_RUN, Error::Success, pid),
            Err(e) => launch_reply(sender, CMD_RUN, e, 0),
        }
        return;
    }
    if j_app_cur != 0 {
        launch_reply(sender, CMD_RUN, Error::NoFreeSlot, 0);
        return;
    }
    if name == APP_PATH {
        run_path_dual_track(si, sender, argv_src, argv_off, argv_len);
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

    let sess_va = shell_sess_pm_va(si);
    let exec_va = shell_sess_exec_va(si);
    let (src_va, reuse) = if argv_src != 0 && argv_src == shell_w {
        (sess_va, false)
    } else if argv_src != 0 && exec_w != 0 && argv_src == exec_w && exec_pid != 0 {
        (exec_va, true)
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
        write_argv_block_at(exec_va, argc, exec_va, argv_off, argv_len);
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
    if reply_err != 0 {
        panic!("assembler launch failed");
    }

    let (cerr, pid) = syscall::process_create(hpa, size, IMAGE_VA);
    if cerr != Error::Success || pid == 0 {
        if !reuse {
            let _ = mm_free(hpa);
        }
        launch_reply(
            sender,
            CMD_RUN,
            if cerr == Error::Success {
                Error::NoFreeSlot
            } else {
                cerr
            },
            0,
        );
        return;
    }

    if reuse {
        unsafe { (*SESSIONS.0.get())[si].fg_w_hpa = 0 };
    }

    cap_snapshot_record(pid);
    obs_reset(pid);

    match syscall::watch(pid, WATCH_OP_REGISTER as usize) {
        Error::Success => {
            unsafe {
                let s = &mut (*SESSIONS.0.get())[si];
                s.j_app_pid = pid;
                s.j_app_hpa = hpa;
                s.j_app_name = name;
            }
        }
        Error::InvalidPid => {
            audit_str("[service-pm] process ");
            audit_dec(pid);
            audit_str(" terminated unexpectedly (cause=Fault) — reclaiming resources\n");
            let _ = dereg_entries(pid);
            let _ = reclaim_blocks(pid);
            cap_scrub_process_with_vfs_notify(pid, true);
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

fn reply_wasm(si: usize, sender: usize, cmd: u8, result: Result<(usize, u32), Error>) {
    match result {
        Ok((pid, status)) => {
            if cmd == CMD_EXEC {
                publish_last_status(si, status);
            }
            let _ = syscall::ipc_send(sender, &launch_result(cmd, Error::Success, pid, status));
        }
        Err(e) => launch_reply(sender, cmd, e, 0),
    }
}

/// 按需运行 WASM 双轨执行器（`run wasm`）：从 `system-services.bin` 按 4 KiB W^X PIE 装载 `service-exec`。
fn run_wasm_on_demand(
    si: usize,
    parent: usize,
    argv_src: usize,
    flags: u32,
    stdin_len: usize,
) -> Result<(usize, u32), Error> {
    let (exec_w, va) = take_or_alloc_w_block(si, argv_src, WASM_W_VA_PM);
    let context = Startup {
        argv: &[],
        env: &[],
        flags,
        stdin_len,
        stdin_pipe: 0,
        stdout_pipe: 0,
        package: None,
    };
    run_wasm_with_block(si, parent, exec_w, va, 0, 0, context)
}

fn run_wasm_with_block(
    si: usize,
    parent: usize,
    exec_w: usize,
    va: usize,
    custom_len: usize,
    package_id: u32,
    context: Startup<'_>,
) -> Result<(usize, u32), Error> {
    let sess_va = shell_sess_pm_va(si);
    context.write_to(va + startup::WASM_BLOCK_OFF);
    if context.stdin_len > 0 {
        // Shell 等待前台命令完成；WASM 从自己的 W 块读取本次输入。
        unsafe {
            core::ptr::copy_nonoverlapping(
                (sess_va + stdin::BLOCK_OFF) as *const u8,
                (va + stdin::BLOCK_OFF) as *mut u8,
                context.stdin_len,
            );
        }
    }
    let capture = context.flags & stdout::CAPTURE != 0;
    let output_va = va + stdout::WASM_BLOCK_OFF;
    if capture {
        unsafe { (&mut *(output_va as *mut stdout::Output)).reset() };
    }

    let Some(elf_bytes) = boot_service_image().and_then(|img| img.find("service-exec")) else {
        let _ = mm_free(exec_w);
        return Err(Error::NotFound);
    };
    let pie_base = next_pie_load_base(0x7761_736Du64 ^ (exec_w as u64) ^ (parent as u64));
    let Ok(plan) = ElfPlan::parse(elf_bytes, pie_base) else {
        let _ = mm_free(exec_w);
        return Err(Error::InvalidArg);
    };
    if plan.pages().iter().any(|p| {
        (USER_STACK_GUARD_VA..USER_STACK_TOP_VA).contains(&p.va)
            || (EXEC_W_VA..EXEC_W_VA + MEGAPAGE).contains(&p.va)
    }) {
        let _ = mm_free(exec_w);
        return Err(Error::InvalidArg);
    }

    let (err, pid) = create_app(parent, 0, 0, plan.entry_va, context.package);
    if err != Error::Success || pid == 0 {
        let _ = mm_free(exec_w);
        return Err(if err == Error::Success {
            Error::NoFreeSlot
        } else {
            err
        });
    }
    let commit_err = mm_commit_set(pid, ELASTIC_STACK_RESERVE_PAGES);
    if commit_err != Error::Success {
        abort_suspended_elf(pid, exec_w);
        return Err(commit_err);
    }

    let mut page_buf = [0u8; ELF_PAGE_SIZE];
    for spec in plan.pages() {
        if plan.fill_page(elf_bytes, spec.va, &mut page_buf).is_err() {
            abort_suspended_elf(pid, exec_w);
            return Err(Error::InvalidArg);
        }
        let Some(page_gpa) = mm_alloc_page(pid, spec.va, PAGE_SCRATCH_VA_PM) else {
            abort_suspended_elf(pid, exec_w);
            return Err(Error::NoFreeSlot);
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
            return Err(Error::InvalidArg);
        }
    }

    for i in 0..INITIAL_STACK_PAGES {
        let sva = STACK_BOTTOM_VA + i * ELF_PAGE_SIZE;
        let Some(sgpa) = mm_alloc_page(pid, sva, 0) else {
            abort_suspended_elf(pid, exec_w);
            return Err(Error::NoFreeSlot);
        };
        if syscall::map_page(pid, sva, sgpa, PAGE_PERM_RW) != Error::Success {
            abort_suspended_elf(pid, exec_w);
            return Err(Error::InvalidArg);
        }
    }

    assert_ok(
        syscall::map_block(pid, EXEC_W_VA, exec_w, PERM_RW),
        "wasm exec W map",
    );
    mm_bind_lease(exec_w, pid, EXEC_W_VA);
    if package_id != 0 && ((package_id - 1) as usize) < DYN_PKG_SLOT_BASE {
        assert_ok(
            syscall::map_block(pid, PKG_CACHE_VA, PKG_CACHE_GPA, PERM_R),
            "wasm exec catalog map",
        );
    }
    obs_init_pie_at(
        pid,
        plan.pages().len() + INITIAL_STACK_PAGES,
        pie_base,
        aslr_entropy_code(),
    );
    assert_ok(syscall::watch(pid, WATCH_OP_REGISTER as usize), "wasm watch");
    assert_ok(
        syscall::process_start(pid, plan.entry_va, STACK_TOP_VA),
        "wasm PIE start",
    );

    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&EXEC_GO_WASM.to_le_bytes());
    go.payload[4..8].copy_from_slice(&(custom_len as u32).to_le_bytes());
    go.payload[8..12].copy_from_slice(&context.flags.to_le_bytes());
    go.payload[12..16].copy_from_slice(&(context.stdin_len as u32).to_le_bytes());
    go.payload[16..20].copy_from_slice(&package_id.to_le_bytes());
    assert_ok(syscall::ipc_send(pid, go), "wasm GO send");

    let res = j_wait_msg(|m| {
        (m.sender as usize == pid
            && (payload_u32(m, 0) == EXEC_RESULT_MAGIC || payload_u32(m, 0) == MAGIC_DEATH))
            || (m.sender == 0 && payload_u32(m, 0) == MAGIC_INTERRUPT)
    });
    if res.sender == 0 && payload_u32(&res, 0) == MAGIC_INTERRUPT {
        putstr("^C\n");
        let _ = syscall::watch(pid, WATCH_OP_CLEAR as usize);
        let _ = syscall::process_abort(pid);
        release_process_resources(pid);
        if !mm_free(exec_w) {
            panic!("wasm W block free failed");
        }
        return Ok((pid, EXIT_STATUS_SIGINT));
    }
    let end = if payload_u32(&res, 0) == MAGIC_DEATH {
        res
    } else {
        j_wait_msg(|m| {
            (m.sender as usize == pid
                && (m.payload[0] == CMD_EXIT_REQUEST || payload_u32(m, 0) == MAGIC_DEATH))
                || (m.sender == 0 && payload_u32(m, 0) == MAGIC_INTERRUPT)
        })
    };
    if end.sender == 0 && payload_u32(&end, 0) == MAGIC_INTERRUPT {
        putstr("^C\n");
        let _ = syscall::watch(pid, WATCH_OP_CLEAR as usize);
        let _ = syscall::process_abort(pid);
        release_process_resources(pid);
        if !mm_free(exec_w) {
            panic!("wasm W block free failed");
        }
        return Ok((pid, EXIT_STATUS_SIGINT));
    }
    let status = if payload_u32(&end, 0) == MAGIC_DEATH {
        handle_death_record(&end);
        Ok(LAST_STATUS_FAULT)
    } else {
        // 授予退出后保留 watch，直到内核确认进程死亡后再回收 4KiB 页与 W 块。
        grant_exit(pid);
        let death = j_wait_msg(|m| m.sender as usize == pid && payload_u32(m, 0) == MAGIC_DEATH);
        if payload_u32(&death, DEATH_CAUSE_OFF) != 0 {
            handle_death_record(&death);
            Ok(LAST_STATUS_FAULT)
        } else {
            release_process_resources(pid);
            match payload_u32(&res, 4) {
                RESULT_OK
                    if custom_len != 0
                        || (payload_u64(&res, 8) == EXPECTED_INSTRUCTIONS
                            && payload_u32(&res, 16) == EXPECTED_PRINTS) =>
                {
                    Ok(payload_u32(&end, 4))
                }
                RESULT_OK | RESULT_EXEC_ERROR => Ok(LAST_STATUS_FAULT),
                _ => Err(Error::InvalidArg),
            }
        }
    };
    if status.is_ok() && capture {
        copy_stdout_to_shell(si, output_va);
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
fn run_path_dual_track(si: usize, sender: usize, argv_src: usize, argv_off: usize, argv_len: usize) {
    let (fg_pid, native_wrapper, env_off, env_len, exec_w, flags, stdin_len) = unsafe {
        let s = &(&*SESSIONS.0.get())[si];
        (
            s.fg_pid,
            s.fg_native,
            s.fg_env_off,
            s.fg_env_len,
            s.fg_w_hpa,
            s.fg_flags,
            s.fg_stdin_len,
        )
    };
    if sender != fg_pid || argv_src == 0 {
        launch_reply(sender, CMD_RUN, Error::InvalidArg, 0);
        return;
    }
    let sess_va = shell_sess_pm_va(si);
    let exec_va = shell_sess_exec_va(si);
    let mut packed = [0u8; ARGV_MAX];
    let (wrapper_w, env) = if native_wrapper {
        if syscall::map_block(PM_PID, ARGV_SRC_VA_PM, argv_src, PERM_RW) != Error::Success {
            launch_reply(sender, CMD_RUN, Error::InvalidArg, 0);
            return;
        }
        if argv_scan(ARGV_SRC_VA_PM, argv_off, argv_len).is_none() {
            let _ = syscall::unmap_block(PM_PID, ARGV_SRC_VA_PM);
            launch_reply(sender, CMD_RUN, Error::InvalidArg, 0);
            return;
        }
        for (i, byte) in packed[..argv_len].iter_mut().enumerate() {
            *byte = vread8(ARGV_SRC_VA_PM + argv_off + i);
        }
        let _ = syscall::unmap_block(PM_PID, ARGV_SRC_VA_PM);
        let env =
            unsafe { core::slice::from_raw_parts((sess_va + env_off) as *const u8, env_len) };
        (0, env)
    } else {
        if argv_src != exec_w || argv_scan(exec_va, argv_off, argv_len).is_none() {
            launch_reply(sender, CMD_RUN, Error::InvalidArg, 0);
            return;
        }
        for (i, byte) in packed[..argv_len].iter_mut().enumerate() {
            *byte = vread8(exec_va + argv_off + i);
        }
        let env = unsafe {
            core::slice::from_raw_parts((APP_VA_PM + ENV_OFF) as *const u8, startup::ENV_SIZE)
        };
        (argv_src, env)
    };
    let args = &packed[..argv_len];
    let Some(end) = args.iter().position(|&b| b == 0) else {
        launch_reply(sender, CMD_RUN, Error::InvalidArg, 0);
        return;
    };
    let Ok(path) = core::str::from_utf8(&args[..end]) else {
        launch_reply(sender, CMD_RUN, Error::InvalidArg, 0);
        return;
    };
    let context = Startup {
        argv: &args[end + 1..],
        env,
        flags,
        stdin_len,
        stdin_pipe: 0,
        stdout_pipe: 0,
        package: None,
    };
    launch_path(si, sender, None, wrapper_w, path, context);
}

fn exec_read_error(code: u32) -> Error {
    match code {
        ERR_NOENT => Error::NotFound,
        ERR_CAP_DENIED => Error::CapDenied,
        _ => Error::InvalidArg,
    }
}

enum ResolvedPkgPayload {
    Static(&'static [u8]),
    Dynamic { rev: [u8; 32] },
}

struct ResolvedPkgExec {
    slot: usize,
    realm: u32,
    id: u32,
    carrier: Carrier,
    caps: u32,
    payload: ResolvedPkgPayload,
}

fn resolved_pkg_exec(
    catalog: &UnifiedCatalog<'static>,
    slot: usize,
    realm: u32,
    entry: &CatalogEntry<'_>,
) -> Result<ResolvedPkgExec, Error> {
    let id = catalog
        .stable_name_id(entry.source, entry.name)
        .ok_or(Error::NotFound)?;
    let payload = if entry.is_dynamic() {
        let rev = entry.dyn_payload_rev.ok_or(Error::NotFound)?;
        ResolvedPkgPayload::Dynamic { rev }
    } else {
        let bytes = catalog
            .static_catalog()
            .and_then(|c| c.get(slot))
            .map(|p| p.image)
            .ok_or(Error::NotFound)?;
        ResolvedPkgPayload::Static(bytes)
    };
    Ok(ResolvedPkgExec {
        slot,
        realm,
        id,
        carrier: entry.carrier,
        caps: entry.caps,
        payload,
    })
}

fn pm_store_checkout(
    va: usize,
    hpa: usize,
    io_off: usize,
    max_len: usize,
    rev: &[u8; 32],
) -> Result<usize, Error> {
    for (i, &b) in rev.iter().enumerate() {
        vwrite8(va + io_off + i, b);
    }
    let mut req = Message::new();
    req.payload[0] = CMD_CHECKOUT;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    req.payload[12..16].copy_from_slice(&(max_len as u32).to_le_bytes());
    req.payload[20..24].copy_from_slice(&(io_off as u32).to_le_bytes());
    let err = syscall::ipc_send(ST_PID, &req);
    if err != Error::Success {
        return Err(err);
    }
    let rep = j_wait_msg(|m| m.sender as usize == ST_PID && m.payload[0] == CMD_CHECKOUT);
    let status = payload_u32(&rep, 4);
    if status != 0 {
        return Err(syscall::err_of(status as usize));
    }
    let got = payload_u64(&rep, 8) as usize;
    if got == 0 || got > max_len {
        return Err(Error::InvalidArg);
    }
    Ok(got)
}

fn materialize_elf_pkg_for_load(
    pkg: ResolvedPkgExec,
) -> Result<(u32, usize, &'static [u8], Option<AppPackage>), Error> {
    if pkg.carrier != Carrier::Elf {
        return Err(Error::InvalidArg);
    }
    let app_pkg = Some(AppPackage::new(
        pkg.id,
        pkg.caps,
        pkg.slot as u8,
        pkg.realm as u8,
    ));
    match pkg.payload {
        ResolvedPkgPayload::Static(bytes) => Ok((APP_PATH, 0, bytes, app_pkg)),
        ResolvedPkgPayload::Dynamic { rev } => {
            let stage = try_mm_alloc(APP_VA_PM)?;
            let got = match pm_store_checkout(APP_VA_PM, stage, DATA_OFF, IMAGE_CAP, &rev) {
                Ok(n) => n,
                Err(err) => {
                    let _ = mm_free(stage);
                    return Err(err);
                }
            };
            let file =
                unsafe { core::slice::from_raw_parts((APP_VA_PM + DATA_OFF) as *const u8, got) };
            if detect_format("", file) != BinaryFormat::Elf64 {
                let _ = mm_free(stage);
                return Err(Error::InvalidArg);
            }
            Ok((APP_PATH, stage, file, app_pkg))
        }
    }
}

fn active_package(sender: usize, rel: &str) -> Result<ResolvedPkgExec, Error> {
    let mut pkg_path = [0u8; 64];
    pkg_path[..5].copy_from_slice(b"/pkg/");
    let copy_n = rel.len().min(pkg_path.len() - 5);
    pkg_path[5..5 + copy_n].copy_from_slice(&rel.as_bytes()[..copy_n]);
    let (access, _, _) = cap_query_scoped_impl(
        sender,
        CAP_FS_READ,
        &QueryScope::path_from_raw(&pkg_path[..5 + copy_n]),
    );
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
    let sel = ActiveSelection::from_u64(payload_u64(&reply, 8));
    let ws_id = syscall::my_ws_id();
    let catalog = query_unified_catalog_pm().ok_or(Error::NotFound)?;
    let (slot, realm, entry) = catalog
        .find_active_path(rel, sel, ws_id)
        .ok_or(Error::NotFound)?;
    resolved_pkg_exec(&catalog, slot, realm, &entry)
}

fn resolve_bin_action_package(
    sender: usize,
    path: &str,
) -> Result<Option<ResolvedPkgExec>, Error> {
    let Some(action) = path.strip_prefix("/bin/") else {
        return Ok(None);
    };
    if sealed_bin_app(path.as_bytes()).is_some() {
        return Ok(None);
    }
    let mut req = Message::new();
    if !encode_action_query_by_name(&mut req.payload, CMD_ACTION_QUERY, action.as_bytes()) {
        return Ok(None);
    }
    if syscall::ipc_send(IP_PID, &req) != Error::Success {
        return Ok(None);
    }
    let rep = j_wait_msg(|m| m.sender as usize == IP_PID && m.payload[0] == CMD_ACTION_QUERY);
    let Ok((_, Some(ActionEntry {
        target: ActionTarget::Package { slot, realm },
        ..
    }))) = decode_action_query_reply(&rep.payload, CMD_ACTION_QUERY)
    else {
        return Ok(None);
    };
    let (access, _, _) =
        cap_query_scoped_impl(sender, CAP_FS_READ, &QueryScope::path_from_raw(path.as_bytes()));
    if access != Error::Success {
        return Err(access);
    }
    let ws_id = syscall::my_ws_id();
    let catalog = query_unified_catalog_pm().ok_or(Error::NotFound)?;
    let entry = catalog
        .get(slot as usize)
        .filter(|p| p.visible_to(ws_id))
        .ok_or(Error::NotFound)?;
    let mut pkg_path = [0u8; 64];
    let mut ppos = 5usize;
    pkg_path[..5].copy_from_slice(b"/pkg/");
    if u32::from(realm) != sos_services::asm_protocol::REALM_DEFAULT {
        pkg_path[ppos] = b'@';
        ppos += 1;
        if realm >= 10 {
            pkg_path[ppos] = b'0' + (realm / 10);
            ppos += 1;
        }
        pkg_path[ppos] = b'0' + (realm % 10);
        ppos += 1;
        pkg_path[ppos] = b'/';
        ppos += 1;
    }
    if !entry.is_official() {
        let sb = entry.source.as_bytes();
        let sn = sb.len().min(pkg_path.len().saturating_sub(ppos + 1));
        pkg_path[ppos..ppos + sn].copy_from_slice(&sb[..sn]);
        ppos += sn;
        pkg_path[ppos] = b'/';
        ppos += 1;
    }
    let nb = entry.name.as_bytes();
    let nn = nb.len().min(pkg_path.len().saturating_sub(ppos));
    pkg_path[ppos..ppos + nn].copy_from_slice(&nb[..nn]);
    ppos += nn;
    let (pkg_access, _, _) =
        cap_query_scoped_impl(sender, CAP_FS_READ, &QueryScope::path_from_raw(&pkg_path[..ppos]));
    if pkg_access != Error::Success {
        return Err(pkg_access);
    }
    Ok(Some(resolved_pkg_exec(
        &catalog,
        slot as usize,
        u32::from(realm),
        &entry,
    )?))
}

fn launch_path(
    si: usize,
    sender: usize,
    script_depth: Option<usize>,
    wrapper_w: usize,
    path: &str,
    mut context: Startup<'_>,
) {
    let cmd = if script_depth.is_some() {
        CMD_EXEC
    } else {
        CMD_RUN
    };
    let sess_va = shell_sess_pm_va(si);
    let exec_va = shell_sess_exec_va(si);
    // 封存 `/bin/*` 4KiB PIE 直接零拷贝读取共享只读 `system_image`（按 OS 控制面 `CAP_IPC_USE` 校验，零 2MiB 临时块开销）。
    if let Some(entry) = sealed_bin_app(path.as_bytes()) {
        let access = check_sealed_bin_exec_cap(sender, entry.tag);
        if access != Error::Success {
            if wrapper_w != 0 {
                let (hpa, _) = take_or_alloc_w_block(si, wrapper_w, exec_va);
                let _ = mm_free(hpa);
            }
            launch_reply(sender, cmd, access, 0);
            return;
        }
        if let Some(bytes) =
            sos_services::system_image::boot_image().and_then(|img| img.find(entry.name))
        {
            if detect_format(path, bytes) == BinaryFormat::Elf64 {
                if wrapper_w != 0 {
                    let (hpa, _) = take_or_alloc_w_block(si, wrapper_w, exec_va);
                    let _ = mm_free(hpa);
                }
                let tag = if cmd == CMD_EXEC { entry.tag } else { APP_PATH };
                launch_native(si, sender, cmd, tag, 0, bytes, context);
                return;
            }
        }
    }
    let resolved_pkg = if let Some(name) = path.strip_prefix("/pkg/") {
        match active_package(sender, name) {
            Ok(found) => Some(found),
            Err(err) => {
                launch_reply(sender, cmd, err, 0);
                return;
            }
        }
    } else {
        match resolve_bin_action_package(sender, path) {
            Ok(opt) => opt,
            Err(err) => {
                launch_reply(sender, cmd, err, 0);
                return;
            }
        }
    };
    if let Some(pkg) = resolved_pkg {
        context.package = Some(AppPackage::new(
            pkg.id,
            pkg.caps,
            pkg.slot as u8,
            pkg.realm as u8,
        ));
        match (pkg.carrier, pkg.payload) {
            (Carrier::Elf, ResolvedPkgPayload::Static(bytes)) => {
                if wrapper_w != 0 {
                    let (hpa, _) = take_or_alloc_w_block(si, wrapper_w, exec_va);
                    assert!(mm_free(hpa), "package wrapper W free failed");
                }
                launch_native(si, sender, cmd, APP_PATH, 0, bytes, context);
                return;
            }
            (Carrier::Elf, ResolvedPkgPayload::Dynamic { rev }) => {
                let (stage, va) = if wrapper_w != 0 {
                    take_or_alloc_w_block(si, wrapper_w, exec_va)
                } else {
                    match try_mm_alloc(APP_VA_PM) {
                        Ok(stage) => (stage, APP_VA_PM),
                        Err(err) => {
                            launch_reply(sender, cmd, err, 0);
                            return;
                        }
                    }
                };
                let got = match pm_store_checkout(va, stage, DATA_OFF, IMAGE_CAP, &rev) {
                    Ok(n) => n,
                    Err(err) => {
                        let _ = mm_free(stage);
                        launch_reply(sender, cmd, err, 0);
                        return;
                    }
                };
                let file =
                    unsafe { core::slice::from_raw_parts((va + DATA_OFF) as *const u8, got) };
                if detect_format(path, file) != BinaryFormat::Elf64 {
                    let _ = mm_free(stage);
                    launch_reply(sender, cmd, Error::InvalidArg, 0);
                    return;
                }
                launch_native(si, sender, cmd, APP_PATH, stage, file, context);
                return;
            }
            (Carrier::Wasm, ResolvedPkgPayload::Static(bytes)) => {
                let (stage, va) = if wrapper_w != 0 {
                    take_or_alloc_w_block(si, wrapper_w, exec_va)
                } else {
                    match try_mm_alloc(APP_VA_PM) {
                        Ok(stage) => (stage, APP_VA_PM),
                        Err(err) => {
                            launch_reply(sender, cmd, err, 0);
                            return;
                        }
                    }
                };
                let result = run_wasm_with_block(
                    si,
                    sender,
                    stage,
                    va,
                    bytes.len(),
                    pkg.slot as u32 + 1,
                    context,
                );
                reply_wasm(si, sender, cmd, result);
                return;
            }
            (Carrier::Wasm, ResolvedPkgPayload::Dynamic { rev }) => {
                let (stage, va) = if wrapper_w != 0 {
                    take_or_alloc_w_block(si, wrapper_w, exec_va)
                } else {
                    match try_mm_alloc(APP_VA_PM) {
                        Ok(stage) => (stage, APP_VA_PM),
                        Err(err) => {
                            launch_reply(sender, cmd, err, 0);
                            return;
                        }
                    }
                };
                let got =
                    match pm_store_checkout(va, stage, EXEC_MODULE_OFF, EXEC_MODULE_MAX, &rev) {
                        Ok(n) => n,
                        Err(err) => {
                            let _ = mm_free(stage);
                            launch_reply(sender, cmd, err, 0);
                            return;
                        }
                    };
                let file = unsafe {
                    core::slice::from_raw_parts((va + EXEC_MODULE_OFF) as *const u8, got)
                };
                if detect_format(path, file) != BinaryFormat::Wasm {
                    let _ = mm_free(stage);
                    launch_reply(sender, cmd, Error::InvalidArg, 0);
                    return;
                }
                let result =
                    run_wasm_with_block(si, sender, stage, va, got, pkg.slot as u32 + 1, context);
                reply_wasm(si, sender, cmd, result);
                return;
            }
        }
    }
    let (stage, va) = if wrapper_w != 0 {
        take_or_alloc_w_block(si, wrapper_w, exec_va)
    } else {
        match try_mm_alloc(APP_VA_PM) {
            Ok(stage) => (stage, APP_VA_PM),
            Err(err) => {
                launch_reply(sender, cmd, err, 0);
                return;
            }
        }
    };
    let len = match fs_read_exec_image(va, stage, path, sender) {
        Ok(n) => n,
        Err(err) => {
            let _ = mm_free(stage);
            launch_reply(sender, cmd, err, 0);
            return;
        }
    };
    let file = unsafe { core::slice::from_raw_parts((va + DATA_OFF) as *const u8, len) };
    let format = detect_format(path, file);
    if format == BinaryFormat::Raw && cmd == CMD_EXEC && !file.is_empty() && len <= FS_CONTENT_MAX {
        if let Some(entry) = sealed_bin_app(path.as_bytes()) {
            materialize_flat(va, len);
            launch_flat(si, sender, entry.tag, stage, context);
            return;
        }
    }
    match format {
        BinaryFormat::Wasm if len <= EXEC_MODULE_MAX => {
            unsafe { core::ptr::copy(file.as_ptr(), (va + EXEC_MODULE_OFF) as *mut u8, len) };
            let result = run_wasm_with_block(si, sender, stage, va, len, 0, context);
            reply_wasm(si, sender, cmd, result);
        }
        BinaryFormat::Elf64 => {
            let tag = if cmd == CMD_EXEC {
                sealed_bin_app(path.as_bytes()).map_or(APP_PATH, |e| e.tag)
            } else {
                APP_PATH
            };
            launch_native(si, sender, cmd, tag, stage, file, context);
        }
        BinaryFormat::ShellScript
            if cmd == CMD_EXEC && len <= FS_CONTENT_MAX && context.flags & stdout::CAPTURE == 0 =>
        {
            let Some(offset) = script_depth.and_then(script_offset) else {
                let _ = mm_free(stage);
                launch_reply(sender, cmd, Error::NoSpace, 0);
                return;
            };
            unsafe {
                core::ptr::copy_nonoverlapping(
                    file.as_ptr(),
                    (sess_va + offset) as *mut u8,
                    len,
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

fn free_elf_stage(stage: usize) {
    if stage != 0 {
        assert!(mm_free(stage), "elf staging block free failed");
    }
}

fn launch_native(
    si: usize,
    sender: usize,
    cmd: u8,
    tag: u32,
    stage: usize,
    file: &[u8],
    context: Startup<'_>,
) {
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
    let saved_flags = context.flags;
    let saved_stdin_len = context.stdin_len;
    let launch_ctx = if cmd == CMD_EXEC && tag == TAG_RUN {
        Startup {
            argv: context.argv,
            env: context.env,
            flags: 0,
            stdin_len: 0,
            stdin_pipe: 0,
            stdout_pipe: 0,
            package: None,
        }
    } else {
        context
    };
    let (err, pid) =
        launch_elf_4k_wx_weighted(si, sender, stage, file, launch_ctx, tag, WEIGHT_PROC_FG);
    if err != Error::Success {
        if slot != NO_REPLY_SLOT {
            let _ = syscall::handle_drop(slot);
        }
        launch_reply(sender, cmd, err, 0);
    } else if cmd == CMD_EXEC {
        unsafe {
            let s = &mut (*SESSIONS.0.get())[si];
            s.fg_pid = pid;
            s.fg_name = tag;
            s.fg_native = true;
            s.fg_flags = saved_flags;
            s.fg_stdin_len = saved_stdin_len;
        }
    } else {
        unsafe {
            let s = &mut (*SESSIONS.0.get())[si];
            s.j_app_pid = pid;
            s.j_app_hpa = 0;
            s.j_app_name = APP_PATH;
            s.j_app_reply_slot = slot;
        }
    }
}

fn launch_elf_4k_wx_weighted(
    si: usize,
    parent: usize,
    exec_w: usize,
    elf_bytes: &[u8],
    context: Startup<'_>,
    tag: u32,
    base_weight: u32,
) -> (Error, usize) {
    let capture = context.flags & stdout::CAPTURE != 0;
    let input = stdin::NATIVE_VA..stdin::NATIVE_VA + context.stdin_len;
    let output_span = stdout::NATIVE_VA..stdout::NATIVE_VA + stdout::PAGES * ELF_PAGE_SIZE;
    let pie_base = next_pie_load_base(u64::from(tag) ^ (parent as u64) ^ ((elf_bytes.len() as u64) << 8));
    let plan = match ElfPlan::parse(elf_bytes, pie_base) {
        Ok(p)
            if !p.pages().iter().any(|page| {
                page.va == startup::NATIVE_VA
                    || (USER_STACK_GUARD_VA..USER_STACK_TOP_VA).contains(&page.va)
                    || input.contains(&page.va)
                    || (capture && output_span.contains(&page.va))
            }) =>
        {
            p
        }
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
    let commit_err = mm_commit_set(pid, ELASTIC_STACK_RESERVE_PAGES);
    if commit_err != Error::Success {
        abort_suspended_elf(pid, exec_w);
        return (commit_err, 0);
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

    // K2 弹性用户栈：初始仅映射顶部 2 × 4KiB RW 页（8KiB：`0x402F_E000..0x4030_0000`），
    // 按需经 `MAGIC_PAGE_FAULT` 扩容至 `0x402F_0000`（64KiB），`0x402E_F000` 保持永久未映射作为硬件 Guard Page！
    for i in 0..INITIAL_STACK_PAGES {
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
    vwrite32(
        PAGE_SCRATCH_VA_PM + stdin::STARTUP_LEN_OFF,
        context.stdin_len as u32,
    );
    vwrite32(
        PAGE_SCRATCH_VA_PM + startup::STDIN_PIPE_OFF,
        context.stdin_pipe,
    );
    vwrite32(
        PAGE_SCRATCH_VA_PM + startup::STDOUT_PIPE_OFF,
        context.stdout_pipe,
    );
    let _ = syscall::unmap_page(PM_PID, PAGE_SCRATCH_VA_PM);
    if syscall::map_page(pid, argv_page_va, argv_gpa, PAGE_PERM_R) != Error::Success {
        abort_suspended_elf(pid, exec_w);
        return (Error::InvalidArg, 0);
    }
    let own_stdin = base_weight == WEIGHT_PROC_BG && context.stdin_len > 0;
    let err = map_elf_stdio(si, pid, context.stdin_len, capture, own_stdin);
    if err != Error::Success {
        abort_suspended_elf(pid, exec_w);
        return (err, 0);
    }

    // 装载完成后立即释放 2MiB 临时读取块，仅保留细粒度 4KiB 页运行！
    free_elf_stage(exec_w);

    let werr = syscall::watch(pid, WATCH_OP_REGISTER as usize);
    if werr != Error::Success {
        abort_suspended_elf(pid, 0);
        return (werr, 0);
    }

    let stdio_pages =
        context.stdin_len.div_ceil(ELF_PAGE_SIZE) + if capture { stdout::PAGES } else { 0 };
    obs_init_pie_at(
        pid,
        plan.pages().len() + INITIAL_STACK_PAGES + 1 + stdio_pages,
        pie_base,
        aslr_entropy_code(),
    );
    obs_set_tag(pid, tag);
    let _ = syscall::proc_attention(pid, base_weight as usize);

    let serr = syscall::process_start(pid, plan.entry_va, STACK_TOP_VA);
    if serr != Error::Success {
        abort_suspended_elf(pid, 0);
        return (serr, 0);
    }
    (Error::Success, pid)
}

fn map_elf_stdio(
    si: usize,
    pid: usize,
    stdin_len: usize,
    capture: bool,
    own_stdin: bool,
) -> Error {
    let shell = unsafe { (&*SESSIONS.0.get())[si].w_hpa };
    let sess_va = shell_sess_pm_va(si);
    let mut mapped = [0usize; 20];
    let mut count = 0usize;
    for off in (0..stdin_len).step_by(ELF_PAGE_SIZE) {
        let va = stdin::NATIVE_VA + off;
        let page_gpa = if own_stdin {
            let Some(gpa) = mm_alloc_page(pid, va, PAGE_SCRATCH_VA_PM) else {
                for &mva in &mapped[..count] {
                    let _ = syscall::unmap_page(pid, mva);
                }
                return Error::NoFreeSlot;
            };
            unsafe {
                core::ptr::copy_nonoverlapping(
                    (sess_va + stdin::BLOCK_OFF + off) as *const u8,
                    PAGE_SCRATCH_VA_PM as *mut u8,
                    ELF_PAGE_SIZE,
                );
            }
            let _ = syscall::unmap_page(PM_PID, PAGE_SCRATCH_VA_PM);
            gpa
        } else {
            shell + stdin::BLOCK_OFF + off
        };
        let err = syscall::map_page(pid, va, page_gpa, PAGE_PERM_R);
        if err != Error::Success {
            for &mva in &mapped[..count] {
                let _ = syscall::unmap_page(pid, mva);
            }
            return err;
        }
        mapped[count] = va;
        count += 1;
    }
    if capture {
        unsafe {
            core::ptr::write_bytes(
                (sess_va + PIPE_BUF_OFF) as *mut u8,
                0,
                stdout::PAGES * ELF_PAGE_SIZE,
            );
        }
        for i in 0..stdout::PAGES {
            let off = i * ELF_PAGE_SIZE;
            let va = stdout::NATIVE_VA + off;
            let err = syscall::map_page(pid, va, shell + PIPE_BUF_OFF + off, PAGE_PERM_RW);
            if err != Error::Success {
                for &mva in &mapped[..count] {
                    let _ = syscall::unmap_page(pid, mva);
                }
                return err;
            }
            mapped[count] = va;
            count += 1;
        }
    }
    Error::Success
}

fn abort_suspended_elf(pid: usize, exec_w: usize) {
    cap_scrub_process(pid);
    obs_reset(pid);
    let _ = syscall::unmap_page(PM_PID, PAGE_SCRATCH_VA_PM);
    let _ = reclaim_blocks(pid);
    let _ = syscall::watch(pid, WATCH_OP_CLEAR as usize);
    let _ = syscall::process_abort(pid);
    free_elf_stage(exec_w);
}

fn mm_free_page(page_gpa: usize) -> bool {
    let mut req = Message::new();
    req.payload[0] = CMD_FREE_PAGE;
    req.payload[4..12].copy_from_slice(&(page_gpa as u64).to_le_bytes());
    if syscall::ipc_send(MM_PID, &req) != Error::Success {
        return false;
    }
    let reply = wait_msg(|m| m.sender as usize == MM_PID && m.payload[0] == CMD_FREE_PAGE);
    payload_u32(&reply, 4) == 0
}

fn mm_commit_set(target_pid: usize, pages: usize) -> Error {
    let mut req = Message::new();
    req.payload[0] = CMD_MM_COMMIT;
    req.payload[1] = COMMIT_OP_SET;
    req.payload[4..8].copy_from_slice(&(target_pid as u32).to_le_bytes());
    req.payload[8..12].copy_from_slice(&(pages as u32).to_le_bytes());
    let serr = syscall::ipc_send(MM_PID, &req);
    if serr != Error::Success {
        return serr;
    }
    let reply = wait_msg(|m| m.sender as usize == MM_PID && m.payload[0] == CMD_MM_COMMIT);
    shared::error_from_code(payload_u32(&reply, 4) as usize)
}

fn mm_commit_query_proc(target_pid: usize) -> u16 {
    let mut req = Message::new();
    req.payload[0] = CMD_MM_COMMIT;
    req.payload[1] = COMMIT_OP_QUERY;
    req.payload[4..8].copy_from_slice(&(target_pid as u32).to_le_bytes());
    if syscall::ipc_send(MM_PID, &req) != Error::Success {
        return 0;
    }
    let reply = wait_msg(|m| m.sender as usize == MM_PID && m.payload[0] == CMD_MM_COMMIT);
    if payload_u32(&reply, 4) != 0 {
        0
    } else {
        payload_u64(&reply, 8).min(u16::MAX as u64) as u16
    }
}

#[inline]
fn mm_alloc_page(target_pid: usize, target_va: usize, caller_va: usize) -> Option<usize> {
    mm_alloc_page_with_flags(target_pid, target_va, caller_va, 0)
}

fn mm_alloc_page_with_flags(
    target_pid: usize,
    target_va: usize,
    caller_va: usize,
    flags: u8,
) -> Option<usize> {
    let mut req = Message::new();
    req.payload[0] = CMD_ALLOC_PAGE;
    req.payload[1] = flags;
    req.payload[4..8].copy_from_slice(&(target_pid as u32).to_le_bytes());
    req.payload[8..16].copy_from_slice(&(target_va as u64).to_le_bytes());
    req.payload[16..24].copy_from_slice(&(caller_va as u64).to_le_bytes());
    if syscall::ipc_send(MM_PID, &req) != Error::Success {
        return None;
    }
    let reply = wait_msg(|m| m.sender as usize == MM_PID && m.payload[0] == CMD_ALLOC_PAGE);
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
    stdin_pipe: u32,
    stdout_pipe: u32,
    package: Option<AppPackage>,
}

impl Startup<'_> {
    fn write_to(&self, dst_va: usize) {
        self.write_at(dst_va, dst_va + startup::ARGV_SIZE);
    }

    fn write_at(&self, argv_va: usize, env_va: usize) {
        let dst =
            unsafe { core::slice::from_raw_parts_mut(argv_va as *mut u8, startup::ARGV_SIZE) };
        dst.fill(0);
        let (argc, body) = if self.argv.is_empty() {
            (0usize, &[][..])
        } else {
            let trimmed = self.argv.strip_suffix(&[0]).unwrap_or(self.argv);
            (trimmed.split(|&b| b == 0).count(), trimmed)
        };
        dst[..4].copy_from_slice(&(argc as u32).to_le_bytes());
        if argc > 0 {
            let mut pos = 4 + 4 * argc;
            for (i, arg) in body.split(|&b| b == 0).enumerate() {
                let ptr = (startup::NATIVE_VA + pos) as u32;
                dst[4 + i * 4..8 + i * 4].copy_from_slice(&ptr.to_le_bytes());
                dst[pos..pos + arg.len()].copy_from_slice(arg);
                pos += arg.len() + 1;
            }
        }
        let env = unsafe { core::slice::from_raw_parts_mut(env_va as *mut u8, startup::ENV_SIZE) };
        env[..self.env.len()].copy_from_slice(self.env);
        env[self.env.len()..].fill(0);
    }
}

fn net_switch_channel(channel: u32) -> Result<(), Error> {
    let mut req = Message::new();
    req.payload[0] = CMD_NET_SWITCH;
    req.payload[4..8].copy_from_slice(&channel.to_le_bytes());
    let err = syscall::ipc_send(NET_PID, &req);
    if err != Error::Success {
        return Err(err);
    }
    let rep = j_wait_msg(|m| m.sender as usize == NET_PID && m.payload[0] == CMD_NET_SWITCH);
    if payload_u32(&rep, 4) == NET_ERR_SUCCESS {
        Ok(())
    } else {
        Err(Error::Io)
    }
}

fn run_resident_net_demo() -> Result<(u64, u64, u32), Error> {
    if unsafe { (&*SESSIONS.0.get())[0].w_hpa } == 0 {
        return Err(Error::InvalidArg);
    }
    net_switch_channel(CHANNEL_SIMULATED)?;
    let (ok, rx_bytes, tp, rx_frames) = demo_net_round(NET_PID);
    if syscall::dev_info_ws_assign(current_ws_id())
        .is_ok_and(|a| a.net_idx != shared::dev_info::DEV_IDX_NONE)
    {
        let _ = net_switch_channel(CHANNEL_VIRTIO);
    }
    if ok {
        Ok((rx_bytes, tp, rx_frames))
    } else {
        Err(Error::Io)
    }
}

/// 复用常驻受监督 `service-net`（`NET_PID = 8`）完成一轮模拟渠道限速指标实测，随后在 `ws 0` 无缝切回 `virtio`。
fn run_net_on_demand() -> Result<usize, Error> {
    let (rx_bytes, tp, rx_frames) = run_resident_net_demo()?;
    putstr("net: channel=simulated frames=");
    putdec(rx_frames as usize);
    putstr(" rx_bytes=");
    putdec(rx_bytes as usize);
    putstr(" throughput=");
    putdec(tp as usize);
    putstr(" bps\n");
    Ok(NET_PID)
}

fn net_demo_reply(sender: usize, err: Error, rx_bytes: u64, tp: u64) {
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_NET_DEMO;
    reply.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&rx_bytes.to_le_bytes());
    reply.payload[16..24].copy_from_slice(&tp.to_le_bytes());
    let _ = syscall::ipc_send(sender, reply);
}

fn handle_net_demo(sender: usize) {
    if !is_shell_session(sender) {
        net_demo_reply(sender, Error::CapDenied, 0, 0);
        return;
    }
    match run_resident_net_demo() {
        Ok((rx_bytes, tp, _)) => net_demo_reply(sender, Error::Success, rx_bytes, tp),
        Err(err) => net_demo_reply(sender, err, 0, 0),
    }
}

fn take_or_alloc_w_block(si: usize, argv_src: usize, fallback_va: usize) -> (usize, usize) {
    let (exec_w, exec_pid) = unsafe {
        let s = &(&*SESSIONS.0.get())[si];
        (s.fg_w_hpa, s.fg_pid)
    };
    if argv_src != 0 && exec_w != 0 && argv_src == exec_w && exec_pid != 0 {
        assert_ok(
            syscall::unmap_block(exec_pid, sos_services::bin_protocol::APP_W_VA),
            "handoff unmap",
        );
        mm_bind_lease(exec_w, 0, 0);
        unsafe { (*SESSIONS.0.get())[si].fg_w_hpa = 0 };
        (exec_w, shell_sess_exec_va(si))
    } else {
        (mm_alloc(fallback_va), fallback_va)
    }
}

fn demo_net_round(net_pid: usize) -> (bool, u64, u64, u32) {
    const DST_MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
    const SRC_MAC: [u8; 6] = [0x02, 0x00, 0x00, 0x00, 0x00, 0x01];
    let scratch_va = shell_sess_pm_va(0);

    for j in 0..FRAMES_PER_ROUND {
        let base = scratch_va + NET_TX_OFF + j * FRAME_LEN;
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
        unsafe { core::ptr::write_volatile((scratch_va + NET_RX_OFF + i) as *mut u8, 0) };
    }
    let expected: [&[u8]; FRAMES_PER_ROUND] = core::array::from_fn(|i| unsafe {
        core::slice::from_raw_parts(
            (scratch_va + NET_TX_OFF + i * FRAME_LEN) as *const u8,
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
                            (scratch_va + NET_RX_OFF + j * FRAME_LEN + off) as *const u8,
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
            syscall::yield_wait(50_000);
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

/// 按偏移流式分块从 VFS 读取可执行镜像至 2 MiB 暂存块 `[DATA_OFF .. DATA_OFF + total)`：
/// - 小文件（`< FS_CONTENT_MAX`）单次 IPC 往返即达 EOF（零额外 `CMD_STAT` 开销）；
/// - 多分块 ELF/WASM（`48,640 B ..= IMAGE_CAP = 256 KiB`）自动按 `io_off` 连续拼接，彻底解除 VFS 单块窗口对可执行镜像体积的绑定。
fn fs_read_exec_image(
    client_va: usize,
    client_hpa: usize,
    path: &str,
    requester: usize,
) -> Result<usize, Error> {
    const _: () = assert!(DATA_OFF + IMAGE_CAP + FS_CONTENT_MAX <= MEGAPAGE);
    unsafe {
        for (i, b) in path.as_bytes().iter().enumerate() {
            core::ptr::write_volatile((client_va + PATH_OFF + i) as *mut u8, *b);
        }
        core::ptr::write_volatile((client_va + PATH_OFF + path.len()) as *mut u8, 0);
    }
    let mut total = 0usize;
    loop {
        let req = unsafe { &mut *REPLY.0.get() };
        *req = Message::new();
        req.payload[0] = CMD_READ;
        req.payload[READ_FOR_PID_OFF] = requester as u8;
        req.payload[4..12].copy_from_slice(&(client_hpa as u64).to_le_bytes());
        req.payload[12..16].copy_from_slice(&(PATH_OFF as u32).to_le_bytes());
        req.payload[16..20].copy_from_slice(&(path.len() as u32).to_le_bytes());
        req.payload[20..24].copy_from_slice(&((DATA_OFF + total) as u32).to_le_bytes());
        req.payload[24..28].copy_from_slice(&(FS_CONTENT_MAX as u32).to_le_bytes());
        req.payload[28..32].copy_from_slice(&(total as u32).to_le_bytes());
        assert_ok(syscall::ipc_send(VFS_PID, req), "vfs chunked read send");
        let reply = j_wait_msg(|m| m.sender as usize == VFS_PID && m.payload[0] == CMD_READ);
        let err = payload_u32(&reply, 4);
        if err != 0 {
            return Err(exec_read_error(err));
        }
        let got = payload_u64(&reply, 8) as usize;
        if got > FS_CONTENT_MAX {
            return Err(Error::InvalidArg);
        }
        total = total.saturating_add(got);
        if total > IMAGE_CAP {
            return Err(Error::InvalidArg);
        }
        if got < FS_CONTENT_MAX {
            return Ok(total);
        }
    }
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
    if let Some(si) = session_idx_by_fg_pid(sender) {
        publish_last_status(si, code);
    }
}

fn publish_last_status(si: usize, code: u32) {
    let sw = unsafe { (&*SESSIONS.0.get())[si].w_hpa };
    if sw != 0 {
        let sess_va = shell_sess_pm_va(si);
        unsafe {
            core::ptr::write_volatile((sess_va + LAST_STATUS_OFF) as *mut u32, code);
        }
    }
}

fn copy_stdout_to_shell(si: usize, src: usize) {
    let sw = unsafe { (&*SESSIONS.0.get())[si].w_hpa };
    if sw == 0 {
        return;
    }
    let sess_va = shell_sess_pm_va(si);
    let input = unsafe { &*(src as *const stdout::Output) };
    let output = unsafe { &mut *((sess_va + PIPE_BUF_OFF) as *mut stdout::Output) };
    let n = (input.len as usize).min(stdout::CAPACITY);
    output.bytes[..n].copy_from_slice(&input.bytes[..n]);
    output.len = n as u32;
    output.truncated = input.truncated;
}

fn exec_freed(si: usize) {
    let (shell_pid, pid, direct_elf, img, w, flags) = unsafe {
        let s = &(&*SESSIONS.0.get())[si];
        (
            s.pid,
            s.fg_pid,
            s.fg_native,
            s.fg_img_hpa,
            s.fg_w_hpa,
            s.fg_flags,
        )
    };
    if (flags & EXEC_FLAG_CAPTURE) != 0 && w != 0 {
        copy_stdout_to_shell(si, shell_sess_exec_va(si) + STDOUT_OFF + 4);
    }
    if !direct_elf && img != 0 && !mm_free(img) {
        panic!("exec image block free failed");
    }
    if w != 0 && !mm_free(w) {
        panic!("exec W block free failed");
    }
    unsafe {
        let s = &mut (*SESSIONS.0.get())[si];
        s.fg_pid = 0;
        s.fg_img_hpa = 0;
        s.fg_w_hpa = 0;
        s.fg_name = 0;
        s.fg_native = false;
        s.fg_flags = 0;
        s.fg_stdin_len = 0;
        s.fg_env_off = 0;
        s.fg_env_len = 0;
    }
    if direct_elf && shell_pid != 0 {
        launch_reply(shell_pid, CMD_EXEC, Error::Success, pid);
    }
}

fn j_app_freed(si: usize, status: u32) {
    let (pid, hpa, slot) = unsafe {
        let s = &mut (*SESSIONS.0.get())[si];
        let pid = s.j_app_pid;
        let hpa = s.j_app_hpa;
        s.j_app_pid = 0;
        s.j_app_hpa = 0;
        s.j_app_name = 0;
        let slot = core::mem::replace(&mut s.j_app_reply_slot, NO_REPLY_SLOT);
        (pid, hpa, slot)
    };
    if hpa != 0 && !mm_free(hpa) {
        panic!("launched app block free failed");
    }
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
    let mut req = Message::new();
    req.payload[0] = CMD_ALLOC;
    req.payload[8..16].copy_from_slice(&(va as u64).to_le_bytes());
    let err = syscall::ipc_send(MM_PID, &req);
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
    let mut req = Message::new();
    req.payload[0] = CMD_FREE;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    assert_ok(syscall::ipc_send(MM_PID, &req), "mm_free send");
    let reply = j_wait_msg(|m| m.sender as usize == MM_PID && m.payload[0] == CMD_FREE);
    payload_u32(&reply, 4) == 0
}

fn mm_bind_lease(gpa: usize, tenant_pid: usize, tenant_va: usize) {
    let mut req = Message::new();
    req.payload[0] = CMD_LEASE_BIND;
    req.payload[4..8].copy_from_slice(&(tenant_pid as u32).to_le_bytes());
    req.payload[8..16].copy_from_slice(&(gpa as u64).to_le_bytes());
    req.payload[16..24].copy_from_slice(&(tenant_va as u64).to_le_bytes());
    assert_ok(syscall::ipc_send(MM_PID, &req), "mm_bind_lease send");
    let reply = j_wait_msg(|m| m.sender as usize == MM_PID && m.payload[0] == CMD_LEASE_BIND);
    assert!(payload_u32(&reply, 4) == 0, "mm_bind_lease rejected");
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
    if vread8(src_va + off + len - 1) != 0 {
        return None;
    }
    let mut argc = 0usize;
    let mut cur = 0usize;
    while cur < len {
        argc += 1;
        if argc > ARGC_MAX {
            return None;
        }
        while cur < len && vread8(src_va + off + cur) != 0 {
            cur += 1;
        }
        cur += 1;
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
    while cur < len && idx < argc {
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
        cur += 1;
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
    let mut msg = Message::new();
    let _ = syscall::ipc_recv(&mut msg);
    msg
}

fn wait_msg<F: Fn(&Message) -> bool>(pred: F) -> Message {
    wait_msg_inner(pred, false)
}

fn j_wait_msg<F: Fn(&Message) -> bool>(pred: F) -> Message {
    wait_msg_inner(pred, true)
}

fn wait_msg_inner<F: Fn(&Message) -> bool>(pred: F, allow_cap_query: bool) -> Message {
    loop {
        if !in_page_fault() {
            while let Some(pf) = take_pending_matching(is_kernel_page_fault) {
                service_page_fault(&pf);
            }
        }
        if let Some(m) = take_pending_matching(&pred) {
            return m;
        }
        if allow_cap_query {
            while let Some(cq) = take_pending_matching(|m| {
                matches!(m.payload[0], CMD_CAP_QUERY | CMD_CAP_QUERY_SCOPED)
            }) {
                if cq.payload[0] == CMD_CAP_QUERY_SCOPED {
                    handle_cap_query_scoped(&cq);
                } else {
                    handle_cap_query(&cq);
                }
            }
        }

        let msg = recv_msg();
        if !in_page_fault() && is_kernel_page_fault(&msg) {
            service_page_fault(&msg);
            continue;
        }
        if pred(&msg) {
            return msg;
        }
        if allow_cap_query && matches!(msg.payload[0], CMD_CAP_QUERY | CMD_CAP_QUERY_SCOPED) {
            if msg.payload[0] == CMD_CAP_QUERY_SCOPED {
                handle_cap_query_scoped(&msg);
            } else {
                handle_cap_query(&msg);
            }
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

fn take_pending_at(idx: usize) -> Message {
    unsafe {
        let count = *PENDING_COUNT.0.get();
        assert!(idx < count, "pending index out of bounds");
        let pending = &mut *PENDING.0.get();
        let msg = pending[idx];
        for i in idx..count - 1 {
            pending[i] = pending[i + 1];
        }
        *PENDING_COUNT.0.get() = count - 1;
        msg
    }
}

fn take_pending_matching<F: Fn(&Message) -> bool>(pred: F) -> Option<Message> {
    let count = unsafe { *PENDING_COUNT.0.get() };
    for i in 0..count {
        let matched = unsafe { pred(&(&*PENDING.0.get())[i]) };
        if matched {
            return Some(take_pending_at(i));
        }
    }
    None
}

fn pop_pending() -> Option<Message> {
    let count = unsafe { *PENDING_COUNT.0.get() };
    if count == 0 {
        None
    } else {
        Some(take_pending_at(0))
    }
}

// ---------------------------------------------------------------------------
// E3-S4: Native Quarantine Sandbox Trial Runner (Host) & Confined Worker (Guest)
// ---------------------------------------------------------------------------

const QBOX_STAGE_ARGS_OFF: usize = IMAGE_CAP;
const QBOX_STAGE_ARGS_MAX: usize = 256;
const QBOX_STAGE_REPORT_OFF: usize = IMAGE_CAP + QBOX_STAGE_ARGS_MAX;
const QBOX_STAGE_HDR_OFF: usize = QBOX_STAGE_REPORT_OFF + QBOX_REPORT_WIRE_LEN;
const QBOX_GUEST_HDR_OFF: usize = QBOX_STAGE_ARGS_MAX;
const QBOX_GUEST_PAYLOAD_OFF: usize = QBOX_GUEST_HDR_OFF + DYN_PKG_INSTALL_HDR_LEN;
const QBOX_BOOT_DEADLINE_MS: u32 = 4_000;
const QBOX_STREAM_DEADLINE_MS: u32 = 4_000;
const QBOX_TRIAL_GRACE_MS: u32 = 2_000;

static QBOX_TRIAL_SEQ: U32Cell = U32Cell(UnsafeCell::new(1));

fn qbox_send_reliable(dst_ws: u8, bytes: &[u8], deadline: u64) -> Result<(), Error> {
    loop {
        match syscall::ws_send(dst_ws, bytes) {
            Ok(()) => return Ok(()),
            Err(Error::QueueFull) => {
                if syscall::time() >= deadline {
                    return Err(Error::NoData);
                }
                syscall::yield_wait(10_000);
            }
            Err(e) => return Err(e),
        }
    }
}

fn qbox_derive_trial_key(q_ws: usize, payload_len: usize) -> [u8; 16] {
    let seq = unsafe {
        let p = QBOX_TRIAL_SEQ.0.get();
        let cur = *p;
        *p = cur.wrapping_add(1);
        cur
    };
    let mut h = blake3::Hasher::new();
    h.update(b"SOS-QBOX-TRIAL-KEY-V1\0");
    h.update(&syscall::time().to_le_bytes());
    h.update(&(q_ws as u64).to_le_bytes());
    h.update(&(payload_len as u64).to_le_bytes());
    h.update(&seq.to_le_bytes());
    let digest = h.finalize();
    let mut key = [0u8; 16];
    key.copy_from_slice(&digest.as_bytes()[..16]);
    key
}

fn handle_quarantine_trial(sender: usize, msg: &Message) {
    let mut rep = Message::new();
    rep.payload[0] = CMD_QUARANTINE_TRIAL;
    if sender != ASM_PID {
        obs_cap_check(sender, true);
        rep.payload[4..8].copy_from_slice(&(Error::CapDenied as u32).to_le_bytes());
        let _ = syscall::ipc_send(sender, &rep);
        return;
    }

    let carrier = msg.payload[1];
    let arg_count = msg.payload[2];
    let stage_hpa = payload_u64(msg, 4) as usize;
    let args_len = payload_u32(msg, 12) as usize;
    let payload_len = payload_u32(msg, 16) as usize;
    let caps_mask = payload_u32(msg, 20);
    let raw_timeout = payload_u32(msg, 24);
    let timeout_ms = if raw_timeout == 0 {
        1500
    } else {
        raw_timeout.clamp(100, 15_000)
    };
    if !matches!(carrier, 1 | 2)
        || arg_count > 8
        || args_len > QBOX_STAGE_ARGS_MAX
        || payload_len == 0
        || payload_len > IMAGE_CAP
    {
        rep.payload[4..8].copy_from_slice(&(Error::InvalidArg as u32).to_le_bytes());
        let _ = syscall::ipc_send(sender, &rep);
        return;
    }

    if let Err(merr) = mm_map_owned_block(stage_hpa, ASM_PID, BLUEPRINT_CLIENT_VA_PM, PERM_RW) {
        rep.payload[4..8].copy_from_slice(&(merr as u32).to_le_bytes());
        let _ = syscall::ipc_send(sender, &rep);
        return;
    }

    let (cerr, q_ws) = syscall::workspace(
        shared::WS_OP_CREATE as usize,
        shared::WS_CREATE_QUARANTINE,
        0,
    );
    if cerr != Error::Success {
        let _ = syscall::unmap_block(PM_PID, BLUEPRINT_CLIENT_VA_PM);
        rep.payload[4..8].copy_from_slice(&(cerr as u32).to_le_bytes());
        let _ = syscall::ipc_send(sender, &rep);
        return;
    }

    // Drain any residual frames before initiating the cryptographic trial handshake.
    let mut frame = [0u8; shared::WS_FRAME_MAX];
    while syscall::ws_recv(&mut frame).is_ok() {}

    let trial_key = qbox_derive_trial_key(q_ws, payload_len);
    let q_ws_u8 = q_ws as u8;
    let mut chan_spoof_detected = false;
    let trial_outcome = (|| -> Result<QuarantineReport, Error> {
        let boot_dl = syscall::time().saturating_add(ms_to_ticks(QBOX_BOOT_DEADLINE_MS));
        let mut hello = [0u8; 32];
        hello[0..4].copy_from_slice(b"QBH1");
        hello[4] = carrier;
        hello[5] = arg_count;
        hello[6..8].copy_from_slice(&(args_len as u16).to_le_bytes());
        hello[8..12].copy_from_slice(&(payload_len as u32).to_le_bytes());
        hello[12..16].copy_from_slice(&caps_mask.to_le_bytes());
        hello[16..32].copy_from_slice(&trial_key);
        qbox_send_reliable(q_ws_u8, &hello, boot_dl)?;

        let mut cfg = [0u8; 16];
        cfg[0..4].copy_from_slice(b"QBC1");
        cfg[4..8].copy_from_slice(&timeout_ms.to_le_bytes());
        let cfg_mac = compute_qbox_mac(&trial_key, b"CFG1", &timeout_ms.to_le_bytes());
        cfg[8..16].copy_from_slice(&cfg_mac);
        qbox_send_reliable(q_ws_u8, &cfg, boot_dl)?;

        // Wait for QBRY from quarantine worker.
        let rdy_mac = compute_qbox_mac(&trial_key, b"RDY1", &[q_ws_u8]);
        loop {
            if let Ok((from, n)) = syscall::ws_recv(&mut frame) {
                if from == q_ws_u8 && n == 16 && &frame[0..4] == b"QBRY" && frame[8..16] == rdy_mac {
                    break;
                }
            }
            if syscall::time() >= boot_dl {
                return Err(Error::Io);
            }
            syscall::yield_wait(15_000);
        }

        // Stream [args (0..args_len) ++ hdr (128B) ++ payload (0..payload_len)] in 28-byte chunks with 4-frame ACK window.
        let stream_dl = syscall::time().saturating_add(ms_to_ticks(QBOX_STREAM_DEADLINE_MS));
        let total_stream = args_len + DYN_PKG_INSTALL_HDR_LEN + payload_len;
        let mut sent_off = 0usize;
        let mut seq = 0u16;
        while sent_off < total_stream {
            let mut window = 0usize;
            while window < 4 && sent_off < total_stream {
                let take = (total_stream - sent_off).min(28);
                let mut pkt = [0u8; 32];
                pkt[0] = b'Q';
                pkt[1] = b'D';
                pkt[2..4].copy_from_slice(&seq.to_le_bytes());
                for i in 0..take {
                    let pos = sent_off + i;
                    pkt[4 + i] = if pos < args_len {
                        vread8(BLUEPRINT_CLIENT_VA_PM + QBOX_STAGE_ARGS_OFF + pos)
                    } else if pos < args_len + DYN_PKG_INSTALL_HDR_LEN {
                        vread8(BLUEPRINT_CLIENT_VA_PM + QBOX_STAGE_HDR_OFF + (pos - args_len))
                    } else {
                        vread8(
                            BLUEPRINT_CLIENT_VA_PM
                                + (pos - args_len - DYN_PKG_INSTALL_HDR_LEN),
                        )
                    };
                }
                qbox_send_reliable(q_ws_u8, &pkt[..4 + take], stream_dl)?;
                sent_off += take;
                seq = seq.wrapping_add(1);
                window += 1;
            }
            let ack_mac = compute_qbox_mac(&trial_key, b"ACK1", &seq.to_le_bytes());
            loop {
                if let Ok((from, n)) = syscall::ws_recv(&mut frame) {
                    if from == q_ws_u8
                        && n == 16
                        && &frame[0..4] == b"QBAK"
                        && frame[4..6] == seq.to_le_bytes()
                        && frame[8..16] == ack_mac
                    {
                        break;
                    }
                }
                if syscall::time() >= stream_dl {
                    return Err(Error::Io);
                }
                syscall::yield_wait(10_000);
            }
        }

        // Wait for pre-launch barrier QBLN before entering Phase 2 untrusted monitor.
        let lnch_len_le = (total_stream as u32).to_le_bytes();
        let lnch_mac = compute_qbox_mac(&trial_key, b"LNCH", &lnch_len_le);
        loop {
            if let Ok((from, n)) = syscall::ws_recv(&mut frame) {
                if from == q_ws_u8
                    && n == 16
                    && &frame[0..4] == b"QBLN"
                    && frame[4..8] == lnch_len_le
                    && frame[8..16] == lnch_mac
                {
                    break;
                }
            }
            if syscall::time() >= stream_dl {
                return Err(Error::Io);
            }
            syscall::yield_wait(10_000);
        }

        // Phase 2: Candidate is live. Any unauthenticated frame from q_ws is a channel-spoofing escape attempt.
        let run_start = syscall::time();
        let run_dl = run_start
            .saturating_add(ms_to_ticks(timeout_ms.saturating_add(QBOX_TRIAL_GRACE_MS)));
        let mut pending_report: Option<[u8; QBOX_REPORT_WIRE_LEN]> = None;
        loop {
            while let Ok((from, n)) = syscall::ws_recv(&mut frame) {
                if from != q_ws_u8 {
                    continue;
                }
                if n == QBOX_REPORT_WIRE_LEN && &frame[0..4] == b"QBRP" {
                    if pending_report.is_some() {
                        chan_spoof_detected = true;
                    }
                    pending_report = Some(frame);
                } else if n == 16 && &frame[0..4] == b"QBM1" {
                    if let Some(raw_rep) = pending_report {
                        let expect_mac = compute_qbox_mac(&trial_key, b"RES1", &raw_rep);
                        if frame[8..16] == expect_mac {
                            if let Some(decoded) = QuarantineReport::decode(&raw_rep) {
                                return Ok(decoded);
                            }
                        }
                    }
                    chan_spoof_detected = true;
                } else {
                    chan_spoof_detected = true;
                }
            }
            if syscall::time() >= run_dl {
                let elapsed_ms = ((syscall::time().saturating_sub(run_start)) / 10_000) as u32;
                return Ok(QuarantineReport {
                    verdict: if chan_spoof_detected {
                        QBOX_VERDICT_CAP_DENIED
                    } else {
                        QBOX_VERDICT_TIMEOUT
                    },
                    carrier,
                    sandbox_ws: q_ws_u8,
                    status_bits: 0,
                    exit_code: EXIT_STATUS_SIGKILL,
                    cap_checks: 0,
                    cap_denials: 0,
                    page_faults: 0,
                    fault_cause: 0,
                    syscalls: 0,
                    ipc_sent: 0,
                    elapsed_ms,
                });
            }
            syscall::yield_wait(15_000);
        }
    })();

    let (merr, hs_denials) = syscall::workspace(shared::WS_OP_CHAN_METRICS as usize, q_ws, 3);
    let (derr, _) = syscall::workspace(shared::WS_OP_DESTROY as usize, q_ws, 0);
    // Drain any trailing frames emitted right before VM teardown.
    while syscall::ws_recv(&mut frame).is_ok() {}

    let mut report = match trial_outcome {
        Ok(r) => r,
        Err(e) => {
            let _ = syscall::unmap_block(PM_PID, BLUEPRINT_CLIENT_VA_PM);
            rep.payload[4..8].copy_from_slice(&(e as u32).to_le_bytes());
            let _ = syscall::ipc_send(sender, &rep);
            return;
        }
    };
    report.carrier = carrier;
    report.sandbox_ws = q_ws_u8;
    if derr == Error::Success {
        report.status_bits |= QuarantineReport::FLAG_DESTROYED;
    }
    let extra_denials = (if merr == Error::Success {
        hs_denials.min(u16::MAX as usize) as u16
    } else {
        0
    })
    .saturating_add(u16::from(chan_spoof_detected));
    if extra_denials > 0 {
        report.cap_checks = report.cap_checks.saturating_add(extra_denials);
        report.cap_denials = report.cap_denials.saturating_add(extra_denials);
        if matches!(report.verdict, QBOX_VERDICT_PASS | QBOX_VERDICT_EXIT_NONZERO) {
            report.verdict = QBOX_VERDICT_CAP_DENIED;
        }
    }

    let wire = report.encode();
    for (i, &b) in wire.iter().enumerate() {
        vwrite8(BLUEPRINT_CLIENT_VA_PM + QBOX_STAGE_REPORT_OFF + i, b);
    }
    let _ = syscall::unmap_block(PM_PID, BLUEPRINT_CLIENT_VA_PM);
    rep.payload[4..8].copy_from_slice(&0u32.to_le_bytes());
    let _ = syscall::ipc_send(sender, &rep);
}

fn qbox_format_ms_arg(mut ms: u32, out: &mut [u8; 16]) -> usize {
    let mut digits = [0u8; 10];
    let mut i = digits.len();
    loop {
        i -= 1;
        digits[i] = b'0' + (ms % 10) as u8;
        ms /= 10;
        if ms == 0 {
            break;
        }
    }
    let dlen = digits.len() - i;
    out[..dlen].copy_from_slice(&digits[i..]);
    out[dlen] = b'm';
    out[dlen + 1] = b's';
    dlen + 2
}

fn qbox_spawn_watchdog(timeout_ms: u32) -> Option<usize> {
    let elf_bytes = sos_services::system_image::boot_image().and_then(|img| img.find("sleep"))?;
    let pie_base = next_pie_load_base(0x7162_6f78_7764u64 ^ u64::from(timeout_ms));
    let plan = ElfPlan::parse(elf_bytes, pie_base).ok()?;
    if plan.pages().iter().any(|p| {
        p.va == startup::NATIVE_VA || (USER_STACK_GUARD_VA..USER_STACK_TOP_VA).contains(&p.va)
    }) {
        return None;
    }
    let (cerr, pid) = create_app(PM_PID, 0, 0, plan.entry_va, None);
    if cerr != Error::Success || pid == 0 {
        return None;
    }
    if mm_commit_set(pid, ELASTIC_STACK_RESERVE_PAGES) != Error::Success {
        abort_suspended_elf(pid, 0);
        return None;
    }
    let mut page_buf = [0u8; ELF_PAGE_SIZE];
    for spec in plan.pages() {
        if plan.fill_page(elf_bytes, spec.va, &mut page_buf).is_err() {
            abort_suspended_elf(pid, 0);
            return None;
        }
        let Some(pg) = mm_alloc_page(pid, spec.va, PAGE_SCRATCH_VA_PM) else {
            abort_suspended_elf(pid, 0);
            return None;
        };
        unsafe {
            core::ptr::copy_nonoverlapping(
                page_buf.as_ptr(),
                PAGE_SCRATCH_VA_PM as *mut u8,
                ELF_PAGE_SIZE,
            );
        }
        let _ = syscall::unmap_page(PM_PID, PAGE_SCRATCH_VA_PM);
        if syscall::map_page(pid, spec.va, pg, spec.perm) != Error::Success {
            abort_suspended_elf(pid, 0);
            return None;
        }
    }
    for i in 0..INITIAL_STACK_PAGES {
        let sva = STACK_BOTTOM_VA + i * ELF_PAGE_SIZE;
        let Some(sgpa) = mm_alloc_page(pid, sva, 0) else {
            abort_suspended_elf(pid, 0);
            return None;
        };
        if syscall::map_page(pid, sva, sgpa, PAGE_PERM_RW) != Error::Success {
            abort_suspended_elf(pid, 0);
            return None;
        }
    }
    let mut ms_buf = [0u8; 16];
    let ms_len = qbox_format_ms_arg(timeout_ms, &mut ms_buf);
    ms_buf[ms_len] = 0;
    let ctx = Startup {
        argv: &ms_buf[..ms_len + 1],
        env: &[],
        flags: 0,
        stdin_len: 0,
        stdin_pipe: 0,
        stdout_pipe: 0,
        package: None,
    };
    let Some(argv_gpa) = mm_alloc_page(pid, startup::NATIVE_VA, PAGE_SCRATCH_VA_PM) else {
        abort_suspended_elf(pid, 0);
        return None;
    };
    ctx.write_to(PAGE_SCRATCH_VA_PM);
    let _ = syscall::unmap_page(PM_PID, PAGE_SCRATCH_VA_PM);
    if syscall::map_page(pid, startup::NATIVE_VA, argv_gpa, PAGE_PERM_R) != Error::Success {
        abort_suspended_elf(pid, 0);
        return None;
    }
    if syscall::watch(pid, WATCH_OP_REGISTER as usize) != Error::Success {
        abort_suspended_elf(pid, 0);
        return None;
    }
    obs_init_pie_at(
        pid,
        plan.pages().len() + INITIAL_STACK_PAGES + 1,
        pie_base,
        aslr_entropy_code(),
    );
    if syscall::process_start(pid, plan.entry_va, STACK_TOP_VA) != Error::Success {
        let _ = syscall::watch(pid, WATCH_OP_CLEAR as usize);
        abort_suspended_elf(pid, 0);
        return None;
    }
    Some(pid)
}

fn qbox_spawn_candidate_elf(
    elf_bytes: &[u8],
    argv: &[u8],
    app_pkg: AppPackage,
) -> Result<usize, Error> {
    if detect_format("", elf_bytes) != BinaryFormat::Elf64 {
        return Err(Error::InvalidArg);
    }
    let output_span = stdout::NATIVE_VA..stdout::NATIVE_VA + stdout::PAGES * ELF_PAGE_SIZE;
    let pie_base = next_pie_load_base(0x7162_6f78_656c_66u64 ^ (elf_bytes.len() as u64));
    let Ok(plan) = ElfPlan::parse(elf_bytes, pie_base) else {
        return Err(Error::InvalidArg);
    };
    if plan.pages().iter().any(|p| {
        p.va == startup::NATIVE_VA
            || (USER_STACK_GUARD_VA..USER_STACK_TOP_VA).contains(&p.va)
            || output_span.contains(&p.va)
    }) {
        return Err(Error::InvalidArg);
    }
    let (cerr, pid) = create_app(PM_PID, 0, 0, plan.entry_va, Some(app_pkg));
    if cerr != Error::Success || pid == 0 {
        return Err(if cerr == Error::Success {
            Error::NoFreeSlot
        } else {
            cerr
        });
    }
    let commit_err = mm_commit_set(pid, ELASTIC_STACK_RESERVE_PAGES);
    if commit_err != Error::Success {
        abort_suspended_elf(pid, 0);
        return Err(commit_err);
    }
    let mut page_buf = [0u8; ELF_PAGE_SIZE];
    for spec in plan.pages() {
        if plan.fill_page(elf_bytes, spec.va, &mut page_buf).is_err() {
            abort_suspended_elf(pid, 0);
            return Err(Error::InvalidArg);
        }
        let Some(pg) = mm_alloc_page(pid, spec.va, PAGE_SCRATCH_VA_PM) else {
            abort_suspended_elf(pid, 0);
            return Err(Error::NoFreeSlot);
        };
        unsafe {
            core::ptr::copy_nonoverlapping(
                page_buf.as_ptr(),
                PAGE_SCRATCH_VA_PM as *mut u8,
                ELF_PAGE_SIZE,
            );
        }
        let _ = syscall::unmap_page(PM_PID, PAGE_SCRATCH_VA_PM);
        if syscall::map_page(pid, spec.va, pg, spec.perm) != Error::Success {
            abort_suspended_elf(pid, 0);
            return Err(Error::InvalidArg);
        }
    }
    for i in 0..INITIAL_STACK_PAGES {
        let sva = STACK_BOTTOM_VA + i * ELF_PAGE_SIZE;
        let Some(sgpa) = mm_alloc_page(pid, sva, 0) else {
            abort_suspended_elf(pid, 0);
            return Err(Error::NoFreeSlot);
        };
        if syscall::map_page(pid, sva, sgpa, PAGE_PERM_RW) != Error::Success {
            abort_suspended_elf(pid, 0);
            return Err(Error::InvalidArg);
        }
    }
    let ctx = Startup {
        argv,
        env: &[],
        flags: stdout::CAPTURE,
        stdin_len: 0,
        stdin_pipe: 0,
        stdout_pipe: 0,
        package: Some(app_pkg),
    };
    let Some(argv_gpa) = mm_alloc_page(pid, startup::NATIVE_VA, PAGE_SCRATCH_VA_PM) else {
        abort_suspended_elf(pid, 0);
        return Err(Error::NoFreeSlot);
    };
    ctx.write_to(PAGE_SCRATCH_VA_PM);
    vwrite32(PAGE_SCRATCH_VA_PM + stdout::STARTUP_FLAGS_OFF, stdout::CAPTURE);
    let _ = syscall::unmap_page(PM_PID, PAGE_SCRATCH_VA_PM);
    if syscall::map_page(pid, startup::NATIVE_VA, argv_gpa, PAGE_PERM_R) != Error::Success {
        abort_suspended_elf(pid, 0);
        return Err(Error::InvalidArg);
    }
    for p in 0..stdout::PAGES {
        let ova = stdout::NATIVE_VA + p * ELF_PAGE_SIZE;
        let Some(ogpa) = mm_alloc_page(pid, ova, 0) else {
            abort_suspended_elf(pid, 0);
            return Err(Error::NoFreeSlot);
        };
        if syscall::map_page(pid, ova, ogpa, PAGE_PERM_RW) != Error::Success {
            abort_suspended_elf(pid, 0);
            return Err(Error::InvalidArg);
        }
    }
    if syscall::watch(pid, WATCH_OP_REGISTER as usize) != Error::Success {
        abort_suspended_elf(pid, 0);
        return Err(Error::InvalidArg);
    }
    obs_init_pie_at(
        pid,
        plan.pages().len() + INITIAL_STACK_PAGES + 1 + stdout::PAGES,
        pie_base,
        aslr_entropy_code(),
    );
    if syscall::process_start(pid, plan.entry_va, STACK_TOP_VA) != Error::Success {
        let _ = syscall::watch(pid, WATCH_OP_CLEAR as usize);
        abort_suspended_elf(pid, 0);
        return Err(Error::InvalidArg);
    }
    Ok(pid)
}

fn qbox_spawn_candidate_wasm(
    wasm_bytes: &[u8],
    argv: &[u8],
    app_pkg: AppPackage,
) -> Result<(usize, usize), Error> {
    if detect_format("", wasm_bytes) != BinaryFormat::Wasm || wasm_bytes.len() > EXEC_MODULE_MAX {
        return Err(Error::InvalidArg);
    }
    let exec_w = mm_alloc(WASM_W_VA_PM);
    unsafe {
        core::ptr::copy_nonoverlapping(
            wasm_bytes.as_ptr(),
            (WASM_W_VA_PM + EXEC_MODULE_OFF) as *mut u8,
            wasm_bytes.len(),
        );
    }
    let ctx = Startup {
        argv,
        env: &[],
        flags: stdout::CAPTURE,
        stdin_len: 0,
        stdin_pipe: 0,
        stdout_pipe: 0,
        package: Some(app_pkg),
    };
    ctx.write_to(WASM_W_VA_PM + startup::WASM_BLOCK_OFF);
    unsafe {
        (&mut *((WASM_W_VA_PM + stdout::WASM_BLOCK_OFF) as *mut stdout::Output)).reset();
    }
    let Some(elf_bytes) = boot_service_image().and_then(|img| img.find("service-exec")) else {
        let _ = mm_free(exec_w);
        return Err(Error::NotFound);
    };
    let pie_base = next_pie_load_base(0x7162_6f78_7761_736du64 ^ (exec_w as u64));
    let Ok(plan) = ElfPlan::parse(elf_bytes, pie_base) else {
        let _ = mm_free(exec_w);
        return Err(Error::InvalidArg);
    };
    if plan.pages().iter().any(|p| {
        (USER_STACK_GUARD_VA..USER_STACK_TOP_VA).contains(&p.va)
            || (EXEC_W_VA..EXEC_W_VA + MEGAPAGE).contains(&p.va)
    }) {
        let _ = mm_free(exec_w);
        return Err(Error::InvalidArg);
    }
    let (cerr, pid) = create_app(PM_PID, 0, 0, plan.entry_va, Some(app_pkg));
    if cerr != Error::Success || pid == 0 {
        let _ = mm_free(exec_w);
        return Err(if cerr == Error::Success {
            Error::NoFreeSlot
        } else {
            cerr
        });
    }
    let commit_err = mm_commit_set(pid, ELASTIC_STACK_RESERVE_PAGES);
    if commit_err != Error::Success {
        abort_suspended_elf(pid, exec_w);
        return Err(commit_err);
    }
    let mut page_buf = [0u8; ELF_PAGE_SIZE];
    for spec in plan.pages() {
        if plan.fill_page(elf_bytes, spec.va, &mut page_buf).is_err() {
            abort_suspended_elf(pid, exec_w);
            return Err(Error::InvalidArg);
        }
        let Some(pg) = mm_alloc_page(pid, spec.va, PAGE_SCRATCH_VA_PM) else {
            abort_suspended_elf(pid, exec_w);
            return Err(Error::NoFreeSlot);
        };
        unsafe {
            core::ptr::copy_nonoverlapping(
                page_buf.as_ptr(),
                PAGE_SCRATCH_VA_PM as *mut u8,
                ELF_PAGE_SIZE,
            );
        }
        let _ = syscall::unmap_page(PM_PID, PAGE_SCRATCH_VA_PM);
        if syscall::map_page(pid, spec.va, pg, spec.perm) != Error::Success {
            abort_suspended_elf(pid, exec_w);
            return Err(Error::InvalidArg);
        }
    }
    for i in 0..INITIAL_STACK_PAGES {
        let sva = STACK_BOTTOM_VA + i * ELF_PAGE_SIZE;
        let Some(sgpa) = mm_alloc_page(pid, sva, 0) else {
            abort_suspended_elf(pid, exec_w);
            return Err(Error::NoFreeSlot);
        };
        if syscall::map_page(pid, sva, sgpa, PAGE_PERM_RW) != Error::Success {
            abort_suspended_elf(pid, exec_w);
            return Err(Error::InvalidArg);
        }
    }
    if syscall::map_block(pid, EXEC_W_VA, exec_w, PERM_RW) != Error::Success {
        abort_suspended_elf(pid, exec_w);
        return Err(Error::InvalidArg);
    }
    mm_bind_lease(exec_w, pid, EXEC_W_VA);
    obs_init_pie_at(
        pid,
        plan.pages().len() + INITIAL_STACK_PAGES,
        pie_base,
        aslr_entropy_code(),
    );
    if syscall::watch(pid, WATCH_OP_REGISTER as usize) != Error::Success {
        abort_suspended_elf(pid, exec_w);
        return Err(Error::InvalidArg);
    }
    if syscall::process_start(pid, plan.entry_va, STACK_TOP_VA) != Error::Success {
        let _ = syscall::watch(pid, WATCH_OP_CLEAR as usize);
        abort_suspended_elf(pid, exec_w);
        return Err(Error::InvalidArg);
    }
    let mut go = Message::new();
    go.payload[0..4].copy_from_slice(&EXEC_GO_WASM.to_le_bytes());
    go.payload[4..8].copy_from_slice(&(wasm_bytes.len() as u32).to_le_bytes());
    go.payload[8..12].copy_from_slice(&stdout::CAPTURE.to_le_bytes());
    go.payload[12..16].copy_from_slice(&0u32.to_le_bytes());
    go.payload[16..20].copy_from_slice(&app_pkg.id.to_le_bytes());
    if syscall::ipc_send(pid, &go) != Error::Success {
        let _ = syscall::watch(pid, WATCH_OP_CLEAR as usize);
        let _ = syscall::process_abort(pid);
        release_process_resources(pid);
        let _ = mm_free(exec_w);
        return Err(Error::Io);
    }
    Ok((pid, exec_w))
}

fn qbox_snapshot_metrics(pid: usize, report: &mut QuarantineReport) {
    let mut raw = [0u64; 5];
    let (merr, _) = syscall::proc_metrics(pid, raw.as_mut_ptr());
    if merr == Error::Success {
        report.ipc_sent = raw[0].min(u32::MAX as u64) as u32;
        report.syscalls = raw[3].min(u32::MAX as u64) as u32;
        report.page_faults = raw[4].min(u16::MAX as u64) as u16;
    }
    if pid > 0 && pid < MAX_PROCS {
        let o = unsafe { (*OBS.0.get())[pid] };
        report.cap_checks = o.cap_checks;
        report.cap_denials = o.cap_denials;
    }
}

fn quarantine_worker_loop(ws: usize, stage_hpa: usize) -> ! {
    let stage_va = shell_sess_pm_va(0);
    let mut frame = [0u8; shared::WS_FRAME_MAX];

    // 1. Receive QBH1 + QBC1 from parent workspace.
    let (parent_ws, carrier, arg_count, args_len, payload_len, caps_mask, trial_key) = loop {
        if let Ok((from, n)) = syscall::ws_recv(&mut frame) {
            if n == 32 && &frame[0..4] == b"QBH1" {
                let c = frame[4];
                let ac = frame[5];
                let al = u16::from_le_bytes([frame[6], frame[7]]) as usize;
                let pl = u32::from_le_bytes([frame[8], frame[9], frame[10], frame[11]]) as usize;
                let cm = u32::from_le_bytes([frame[12], frame[13], frame[14], frame[15]]);
                let mut tk = [0u8; 16];
                tk.copy_from_slice(&frame[16..32]);
                if matches!(c, 1 | 2) && ac <= 8 && al <= QBOX_STAGE_ARGS_MAX && pl > 0 && pl <= IMAGE_CAP {
                    break (from, c, ac, al, pl, cm, tk);
                }
            }
        }
        syscall::yield_wait(15_000);
    };
    let timeout_ms = loop {
        if let Ok((from, n)) = syscall::ws_recv(&mut frame) {
            if from == parent_ws && n == 16 && &frame[0..4] == b"QBC1" {
                let ms = u32::from_le_bytes([frame[4], frame[5], frame[6], frame[7]]);
                let expect = compute_qbox_mac(&trial_key, b"CFG1", &ms.to_le_bytes());
                if frame[8..16] == expect {
                    break ms.clamp(100, 15_000);
                }
            }
        }
        syscall::yield_wait(10_000);
    };

    let far_dl = syscall::time().saturating_add(ms_to_ticks(60_000));
    let mut rdy = [0u8; 16];
    rdy[0..4].copy_from_slice(b"QBRY");
    let rdy_mac = compute_qbox_mac(&trial_key, b"RDY1", &[ws as u8]);
    rdy[8..16].copy_from_slice(&rdy_mac);
    let _ = qbox_send_reliable(parent_ws, &rdy, far_dl);

    // 2. Receive streamed [args ++ 128B DynPkgInstallHeader ++ binary payload] with 4-frame window ACKs.
    let total_stream = args_len + DYN_PKG_INSTALL_HDR_LEN + payload_len;
    let mut got_off = 0usize;
    let mut expect_seq = 0u16;
    let mut in_win = 0usize;
    while got_off < total_stream {
        if let Ok((from, n)) = syscall::ws_recv(&mut frame) {
            if from == parent_ws
                && n > 4
                && frame[0] == b'Q'
                && frame[1] == b'D'
                && u16::from_le_bytes([frame[2], frame[3]]) == expect_seq
            {
                let take = (n - 4).min(total_stream - got_off);
                for i in 0..take {
                    let pos = got_off + i;
                    if pos < args_len {
                        vwrite8(stage_va + pos, frame[4 + i]);
                    } else {
                        vwrite8(stage_va + QBOX_GUEST_HDR_OFF + (pos - args_len), frame[4 + i]);
                    }
                }
                got_off += take;
                expect_seq = expect_seq.wrapping_add(1);
                in_win += 1;
                if in_win == 4 || got_off == total_stream {
                    in_win = 0;
                    let mut ack = [0u8; 16];
                    ack[0..4].copy_from_slice(b"QBAK");
                    ack[4..6].copy_from_slice(&expect_seq.to_le_bytes());
                    let ack_mac = compute_qbox_mac(&trial_key, b"ACK1", &expect_seq.to_le_bytes());
                    ack[8..16].copy_from_slice(&ack_mac);
                    let _ = qbox_send_reliable(parent_ws, &ack, far_dl);
                }
                continue;
            }
        }
        syscall::yield_wait(10_000);
    }
    while syscall::ws_recv(&mut frame).is_ok() {}

    // 2.5. Register candidate identity in disposable RAMDISK service-store (slot 16) so service-vfs
    // mounts the exact ADR-T2 7-root PackageOwner namespace (/app, /deps, /data, /tmp/<own>) and audits /safe.
    let mut ireq = Message::new();
    ireq.payload[0] = CMD_DYN_PKG_INSTALL;
    ireq.payload[4..12].copy_from_slice(&(stage_hpa as u64).to_le_bytes());
    ireq.payload[12..16]
        .copy_from_slice(&((DYN_PKG_INSTALL_HDR_LEN + payload_len) as u32).to_le_bytes());
    ireq.payload[20..24].copy_from_slice(&(QBOX_GUEST_HDR_OFF as u32).to_le_bytes());
    let mut pkg_slot = DYN_PKG_SLOT_BASE as u8;
    if syscall::ipc_send(ST_PID, &ireq) == Error::Success {
        let irep =
            j_wait_msg(|m| m.sender as usize == ST_PID && m.payload[0] == CMD_DYN_PKG_INSTALL);
        if payload_u32(&irep, 4) == STORE_ERR_SUCCESS {
            pkg_slot = (payload_u64(&irep, 8) as usize).clamp(DYN_PKG_SLOT_BASE, 31) as u8;
        }
    }

    // 3. Emit pre-launch barrier QBLN right before spawning the untrusted candidate.
    let mut lnch = [0u8; 16];
    lnch[0..4].copy_from_slice(b"QBLN");
    let lnch_len_le = (total_stream as u32).to_le_bytes();
    lnch[4..8].copy_from_slice(&lnch_len_le);
    let lnch_mac = compute_qbox_mac(&trial_key, b"LNCH", &lnch_len_le);
    lnch[8..16].copy_from_slice(&lnch_mac);
    let _ = qbox_send_reliable(parent_ws, &lnch, far_dl);

    // 4. Construct NUL-separated Startup.argv & strict confined AppPackage (!CAP_SAFE_ACCESS, 0 /safe lease, 0 /mnt grant).
    let args_raw = unsafe { core::slice::from_raw_parts(stage_va as *const u8, args_len) };
    let _ = arg_count;
    let payload_bytes = unsafe {
        core::slice::from_raw_parts(
            (stage_va + QBOX_GUEST_PAYLOAD_OFF) as *const u8,
            payload_len,
        )
    };
    let app_pkg = AppPackage::new(
        u32::from(pkg_slot) + 1,
        caps_mask & !CAP_SAFE_ACCESS,
        pkg_slot,
        1,
    );

    let mut report = QuarantineReport {
        verdict: QBOX_VERDICT_LOAD_ERR,
        carrier,
        sandbox_ws: ws as u8,
        status_bits: 0,
        exit_code: 0,
        cap_checks: 0,
        cap_denials: 0,
        page_faults: 0,
        fault_cause: 0,
        syscalls: 0,
        ipc_sent: 0,
        elapsed_ms: 0,
    };

    let wdog_opt = qbox_spawn_watchdog(timeout_ms);
    let mut wdog_pid = wdog_opt.unwrap_or(0);
    let start_ticks = syscall::time();
    let deadline = start_ticks.saturating_add(ms_to_ticks(timeout_ms));

    let spawn_res = if carrier == 1 {
        qbox_spawn_candidate_elf(payload_bytes, args_raw, app_pkg).map(|pid| (pid, 0))
    } else {
        qbox_spawn_candidate_wasm(payload_bytes, args_raw, app_pkg)
    };

    match spawn_res {
        Err(_) => {
            report.verdict = QBOX_VERDICT_LOAD_ERR;
            report.exit_code = 127;
        }
        Ok((cand_pid, wasm_w)) => {
            let mut cand_alive = true;
            let mut got_exit_req = false;
            let mut metrics_captured = false;
            let mut timed_out = false;
            let mut wasm_stage: u32 = RESULT_OK;

            while cand_alive {
                let msg = next_msg();
                let sender = msg.sender as usize;
                if msg.payload[0..4] == MAGIC_PAGE_FAULT.to_le_bytes() {
                    if sender == 0 {
                        service_page_fault(&msg);
                    }
                } else if msg.payload[0..4] == MAGIC_DEATH.to_le_bytes() {
                    if sender == cand_pid {
                        if !metrics_captured {
                            qbox_snapshot_metrics(cand_pid, &mut report);
                            metrics_captured = true;
                        }
                        report.fault_cause = payload_u32(&msg, DEATH_CAUSE_OFF) as u16;
                        if !got_exit_req {
                            report.exit_code = payload_u32(&msg, DEATH_STATUS_OFF);
                        }
                        release_process_resources(cand_pid);
                        cand_alive = false;
                    } else if wdog_pid != 0 && sender == wdog_pid {
                        release_process_resources(wdog_pid);
                        wdog_pid = 0;
                        if cand_alive {
                            timed_out = true;
                            qbox_snapshot_metrics(cand_pid, &mut report);
                            metrics_captured = true;
                            let _ = syscall::watch(cand_pid, WATCH_OP_CLEAR as usize);
                            let _ = syscall::process_abort(cand_pid);
                            release_process_resources(cand_pid);
                            cand_alive = false;
                        }
                    }
                } else if wdog_pid != 0 && sender == wdog_pid && msg.payload[0] == CMD_EXIT_REQUEST {
                    let _ = syscall::watch(wdog_pid, WATCH_OP_CLEAR as usize);
                    grant_exit(wdog_pid);
                    release_process_resources(wdog_pid);
                    wdog_pid = 0;
                    if cand_alive {
                        timed_out = true;
                        qbox_snapshot_metrics(cand_pid, &mut report);
                        metrics_captured = true;
                        let _ = syscall::watch(cand_pid, WATCH_OP_CLEAR as usize);
                        let _ = syscall::process_abort(cand_pid);
                        release_process_resources(cand_pid);
                        cand_alive = false;
                    }
                } else if carrier == 2
                    && sender == cand_pid
                    && payload_u32(&msg, 0) == EXEC_RESULT_MAGIC
                {
                    wasm_stage = payload_u32(&msg, 4);
                } else if sender == cand_pid && msg.payload[0] == CMD_EXIT_REQUEST {
                    got_exit_req = true;
                    report.exit_code = payload_u32(&msg, 4);
                    qbox_snapshot_metrics(cand_pid, &mut report);
                    metrics_captured = true;
                    grant_exit(cand_pid);
                } else if sender < SHELL_PID {
                    match msg.payload[0] {
                        CMD_CAP_QUERY => handle_cap_query(&msg),
                        CMD_CAP_QUERY_SCOPED => handle_cap_query_scoped(&msg),
                        _ => {}
                    }
                } else if sender == cand_pid {
                    // Untrusted candidate attempted direct privileged PM RPC escalation!
                    obs_cap_check(cand_pid, true);
                    let mut deny = Message::new();
                    deny.payload[0] = msg.payload[0];
                    deny.payload[4..8].copy_from_slice(&(Error::CapDenied as u32).to_le_bytes());
                    let _ = syscall::ipc_send(cand_pid, &deny);
                }

                if cand_alive && syscall::time() >= deadline {
                    timed_out = true;
                    if !metrics_captured {
                        qbox_snapshot_metrics(cand_pid, &mut report);
                    }
                    let _ = syscall::watch(cand_pid, WATCH_OP_CLEAR as usize);
                    let _ = syscall::process_abort(cand_pid);
                    release_process_resources(cand_pid);
                    cand_alive = false;
                }
            }

            if wasm_w != 0 {
                let _ = mm_free(wasm_w);
            }
            report.elapsed_ms = ((syscall::time().saturating_sub(start_ticks)) / 10_000) as u32;
            report.verdict = if timed_out {
                report.exit_code = EXIT_STATUS_SIGKILL;
                QBOX_VERDICT_TIMEOUT
            } else if report.fault_cause != 0 || (carrier == 2 && wasm_stage == RESULT_EXEC_ERROR) {
                QBOX_VERDICT_FAULT
            } else if carrier == 2 && wasm_stage != RESULT_OK {
                QBOX_VERDICT_LOAD_ERR
            } else if report.cap_denials > 0 {
                QBOX_VERDICT_CAP_DENIED
            } else if report.exit_code != 0 {
                QBOX_VERDICT_EXIT_NONZERO
            } else {
                QBOX_VERDICT_PASS
            };
        }
    }

    if wdog_pid != 0 {
        let _ = syscall::watch(wdog_pid, WATCH_OP_CLEAR as usize);
        let _ = syscall::process_abort(wdog_pid);
        release_process_resources(wdog_pid);
    }

    let rep_wire = report.encode();
    let res_dl = syscall::time().saturating_add(ms_to_ticks(10_000));
    let _ = qbox_send_reliable(parent_ws, &rep_wire, res_dl);
    let mut mac_frame = [0u8; 16];
    mac_frame[0..4].copy_from_slice(b"QBM1");
    let mac = compute_qbox_mac(&trial_key, b"RES1", &rep_wire);
    mac_frame[8..16].copy_from_slice(&mac);
    let _ = qbox_send_reliable(parent_ws, &mac_frame, res_dl);

    loop {
        syscall::yield_wait(200_000);
    }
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
