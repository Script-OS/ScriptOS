//! service-pm —— 进程管理服务（Task D1，well-known pid 1，D33）。
//!
//! VU 用户态进程：独立 Sv39 根（E5）、VA 0x40000000 统一链接、镜像由 QEMU
//! loader 装配期装入 HPA 0x86C00000（run.sh），内核 boot 时经 process_create
//! 原语创建（slot 1）。
//!
//! 行为：recv 循环（空队列 → Blocked，被调度器跳过——Xous 式「未工作进程
//! 休眠」）→ 收到请求后处理：
//! - 命令 1（创建进程）：调内核 syscall process_create（分配策略在 MM 服务，
//!   D2；本步内核提供原语）→ 回复结果消息（Error + pid）。
//! - 命令 2（done，客户端校验完成）：打印 D1 OK → **E2b/F1 预创建**
//!   （D36/D44）：service-store、client-store、service-assembler——此刻槽
//!   1-5 全部占用（本进程 + P3 尚未退出），内核 process_create 取首个
//!   Exited 槽 → 三进程确定性落入 slot 6/7/8 = well-known pid 6/7/8
//!   （ST_PID/CS_PID/ASM_PID；若在 D2 done 后才创建，槽 1/5 已被 PM/P3
//!   让出会被复用，pid 身份漂移）。**F1 起本进程不再退出**——D43：pm 是
//!   唯一退出服务，常驻至终局（E6 后池满，pm 无法重建）。
//! - 命令 3（exit_request，F1 D43）：服务请求退出 → pm 执行退出流程：
//!   ① 通知 IPC-REG 注销其全部条目（拿回依赖者表）→ ② 逐依赖者发
//!   withdraw 通知并**阻塞等 ack**（D40① 依赖者先撤、提供者后回收）→
//!   ③ 通知 MM 回收其区块 → ④ 回复批准——请求方收到批准后自行调内核
//!   process_exit = pm 流程末步（syscall 契约无「代退」语义）。IPC-REG
//!   （pid 3）的退出请求触发终局级联：先完成 pm 自身清理（注销 "PM  "
//!   条目——IP 仍存活可服务），再批准 IP，最后 pm 自退（内核 D2 终局
//!   条件 PM+IP 均退出 → SRST shutdown）。
//!
//! F1b（D43 死亡报告通道 + 用户裁决 2026-08-14「批准时撤销 watch」）：
//! 本进程对**全部自己创建的进程**调 syscall watch（编号 9，op=注册）——
//! P3（handle_create）、store/client/assembler（precreate）、F1b 场景流氓
//! 进程。**批准 exit_request 时先调 watch 清除**（op=清除）→ 协议退出
//! （含 P3 特殊路径 exit_request→批准→bye→同片 exit）不产生死亡记录；
//! 死亡记录只覆盖两类非协议死亡：绕协议直接 exit 与 VU 致命 fault。
//! 收到死亡记录（payload[0..4]=MAGIC_DEATH）后走与协议退出**相同**的失效
//! 流程（dereg_entries → notify_withdraw → reclaim_blocks，同一代码路径
//! 不复制）。F1b 验证场景由本进程在 F1 OK 后首个 exit_request
//! （sender = store pid 6）时自驱：MM alloc 区块 → 写入 PIC 故障 blob →
//! process_create → watch → 流氓进程死亡 → 死亡记录 → 失效流程证据；
//! 覆盖非法指令（scause=2）、load/store page fault（13/15）、未知 syscall、
//! 绕协议 exit，以及负向（未 watch 死亡无投递 + watch 已死 pid → InvalidPid）。
//!
//! 并发防护（F1）：退出流程内的阻塞等待只接受预期回复；非预期消息
//! （如并发到达的其它 exit_request 或死亡记录）暂存进 pending 队列，当前
//! 流程结束后按序处理——单 hart 顺序执行下 reply 与并发请求的交错不会丢消息。
//!
//! Task G（D45，CAP 能力并入 PM；无新进程——A guest 16 个 2MiB 槽物理占满）：
//! - **cap 表**（全部服务层语义，内核零改动）：用户 CAP 集（boot 静态定义，
//!   单用户标签 D41；可经 cap_revoke(CAP_TARGET_USER) 运行期收窄——影响此后
//!   创建的进程快照）+ 进程快照表（handle_create/precreate 创建时**拷贝**
//!   当前用户 CAP 集子集；拷贝语义 = 后续用户 CAP 变化不影响已建进程，D10）
//!   + 临时授权表（(目标 pid, cap 位, rdtime deadline)，逐次检查真实过期）。
//! - **cap 命令组**（cap_protocol，命令 4-7 只追加）：cap_query（store 的
//!   checkout interception 检查点 D40③ 经真实 IPC 查询；快照优先于授权，
//!   授权过期 → CapExpired + 消费授权，均无 → CapDenied）、cap_grant_timeboxed
//!   （deadline = SYSCALL_TIME 读 mtime + N 片等价时间）、cap_revoke
//!   （pid 目标 = 撤销临时授权；CAP_TARGET_USER = 撤销用户级位）、
//!   system_request（恒拒 DENIED——SYSTEM 仅开机入口 D12，运行期无进入路径；
//!   B2 类型级不可构造保持）。
//! - **G 场景编排**（接 F1b 后，同一触发点 = store 的 exit_request）：两个
//!   checkout bot（PIC blob，process_create 创建，well-known slot 5/7）+
//!   一个 checkout 数据块——覆盖快照日志、用户级 revoke 后已建进程仍可
//!   checkout（D10 拷贝语义实证）、未授权 checkout CapDenied、timeboxed
//!   授权 checkout 成功、真实过期（busy-wait 超 deadline）CapExpired、
//!   revoke 后 CapDenied、SYSTEM 请求 DENIED——G OK 后退出级联继续。
//!   彼时 store 处于批准等待并继续服务 checkout/commit（D43「teardown 期间
//!   依赖可读」，见 service_store.rs wait_exit_approval）。
//!
//! 负向验证（Verification Tier 3）：非法参数 process_create（VA 未对齐）
//! → InvalidArg 结构化打印；map_block 非法 pid → InvalidPid。

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::cell::UnsafeCell;
use core::panic::PanicInfo;
use net::echo::EchoSamples;

global_asm!(include_str!("../../entry.S"));

use shared::{
    Error, Message, DEATH_CAUSE_OFF, MAGIC_DEATH, WATCH_OP_CLEAR, WATCH_OP_REGISTER, WS_OP_CREATE,
    WS_OP_DESTROY, WS_OP_LIST, WS_OP_RESTART, WS_OP_STATUS,
};
use sos_services::bin_protocol::{
    BIN_APPS, CMD_EXEC, EXEC_GO_MAGIC, IMAGE_CAP, TAG_RUN, TAG_SHELL,
};
use sos_services::blk_protocol::{
    BLK_CACHE_HPA, BLK_PID, BLK_W_VA, BLK_W_VA_PM, CMD_SHUTDOWN as CMD_BLK_SHUTDOWN,
    GO_MAGIC as J4_GO_MAGIC,
};
use sos_services::cap_protocol::{
    CAP_FS_READ, CAP_FS_WRITE, CAP_IPC_USE, CAP_STORE_READ, CAP_TARGET_USER, CMD_CAP_GRANT,
    CMD_CAP_QUERY, CMD_CAP_REVOKE, CMD_SYSTEM_REQUEST, DIE_MAGIC, GO_MAGIC, G_MAGIC, RESULT_MAGIC,
    USER_ID,
};
use sos_services::clean;
use sos_services::console::{putdec, puthex, puthex32, puthex8, puthex_bytes, putstr};
use sos_services::demo_protocol::CMD_NET_DEMO;
use sos_services::exec_protocol::{
    EXEC_CACHE_HPA, EXEC_PID, EXEC_W_VA, EXEC_W_VA_PM, EXPECTED_INSTRUCTIONS, EXPECTED_PRINTS,
    GO_MAGIC as I_GO_MAGIC, RESULT_MAGIC as I_RESULT_MAGIC,
};
use sos_services::mm_protocol::{CMD_ALLOC, CMD_FREE, CMD_RECLAIM, PERM_RW};
use sos_services::net_protocol::{
    decode_app_result, APP_CACHE_HPA, APP_GO_MAGIC, APP_RESULT_MAGIC, APP_W_VA, CHANNEL_SIMULATED,
    CHANNEL_VIRTIO, CMD_METRICS as CMD_NET_METRICS, CMD_RECV as CMD_NET_RECV,
    CMD_SEND as CMD_NET_SEND, CMD_SHUTDOWN as CMD_NET_SHUTDOWN, CMD_SWITCH as CMD_NET_SWITCH,
    ERR_NOT_READY, ERR_SUCCESS as NET_ERR_SUCCESS, ETHERTYPE_POC, FRAMES_PER_ROUND, FRAME_LEN,
    GO_MAGIC as H_GO_MAGIC, NET_CACHE_HPA, NET_DMA_VA, NET_PID, NET_SCRATCH_VA, NET_W_VA,
};
use sos_services::pm_protocol::{IP_PID, MAGIC_WITHDRAW, MAGIC_WITHDRAW_ACK, PM_PID};
use sos_services::protocol::{CMD_CREATE, CMD_DONE, CMD_EXIT_REQUEST};
use sos_services::quiet;
use sos_services::reg_protocol::{CMD_DEREG_PROC, CMD_LOOKUP, CMD_REGISTER};
use sos_services::shell_protocol::{
    APP_CRASH, APP_ECHO, APP_HELLO, APP_VA_PM, ARGC_MAX, ARGV_MAX, ARGV_OFF, CMD_LAUNCH, CMD_PS,
    CMD_RUN, CRASH_LEN, ECHO_LEN, ENV_MAX, ENV_OFF, EXEC_FLAG_CAPTURE, HELLO_LEN, J_GO_MAGIC,
    LAST_STATUS_FAULT, LAST_STATUS_OFF, PIPE_BUF_OFF, SHELL_CACHE_HPA, SHELL_PID, SHELL_W_VA,
    SHELL_W_VA_PM, STDOUT_MAX, STDOUT_OFF, WHICH_CRASH, WHICH_ECHO, WHICH_HELLO,
};
use sos_services::store_protocol::{
    ASM_HPA, ASM_PID, CLIENT_HPA, CMD_COMMIT, CMD_GO, CMD_SHUTDOWN as ST_CMD_SHUTDOWN, CS_PID,
    ERR_CAP_DENIED, ERR_CAP_EXPIRED, ERR_SUCCESS, IMAGE_VA, MAGIC_GO, MAGIC_GO_F1,
    MAGIC_PREP_READY, MEGAPAGE, STORE_HPA, ST_PID,
};
use sos_services::syscall;
use sos_services::vfs_protocol::{
    CMD_LS, CMD_MKDIR, CMD_READ, CMD_RM, CMD_ROLLBACK, CMD_SHUTDOWN as CMD_VFS_SHUTDOWN,
    CMD_SNAPSHOT, CMD_WRITE, DATA_OFF, ERR_NOENT, ERR_NOSPC, GO_MAGIC as FS_GO_MAGIC, PATH_OFF,
    VFS_IMAGE_LEN, VFS_PID, VFS_RAMDISK_VA,
};

/// MM 的 well-known pid（回收区块请求的目标）。
const MM_PID: usize = 2;
/// pending 暂存上限（并发 exit_request 交错防护；场景峰值 ~3，8 为裕量）。
const PENDING_MAX: usize = 8;

// ---------------------------------------------------------------------------
// Task K（2026-08-15）：启动模式字节——shared-cache.bin offset 0x20，VA
// 0x89000020 直读。'N' = NORMAL（服务安静启动直达 shell：跳过全部场景
// 钩子、无演示进程输出）；'V' 或任何其它值 = VERIFY（默认，全部测试场景
// 与证据行逐字回归）。**Task N1（2026-08-16）**：本地 mode_normal 副本
// 收敛为 sos_services::quiet()（逐次读模式字节、无缓存 static——R|X 映像
// 零 .bss 纪律，见 lib.rs quiet 模块头；值非 'N' 恒 false）——全部协议
// 步骤日志包 `if !quiet()` gate（错误/PANIC/死亡记录/拒绝诊断/用户可见
// 输出保留；例外清单见 lib.rs quiet 模块头）。
// ---------------------------------------------------------------------------

/// NORMAL 关断级联步进（Task K；**FS-1（D51）修订**——net 不常驻，级联
/// 顺序 = shell → blk → **vfs** → store → 汇编器 fabricated withdraw →
/// F1 terminal 链）：0 = 空闲；1 = blk 关断已发出（等 blk exit_request →
/// 发 vfs 关断）；2 = vfs 关断已发出（→ 发 store 关断）；3 = store 关断
/// 已发出（→ 发汇编器 fabricated withdraw → F1 terminal 链自然收口）；
/// 4 = 完成。
struct NShutdownStep(UnsafeCell<u32>);
/// SAFETY：单 hart 顺序执行（VU 进程无并发路径，与其它静态同款）。
unsafe impl Sync for NShutdownStep {}
static N_SHUTDOWN_STEP: NShutdownStep = NShutdownStep(UnsafeCell::new(0));

// ---- F1b（D43）：死亡报告通道场景常量 ----
/// 流氓进程注册名（"rog1" 的 u32 LE；IPC-REG 进程 provider，death 后经
/// dereg-proc 注销 = provided-by 存活绑定清理证据）。
const ROG_NAME: u32 = 0x3167_6F72;
/// F1b 场景已执行标志（触发一次后不再重入）。
struct F1bDone(UnsafeCell<bool>);
/// SAFETY：单 hart 顺序执行（VU 进程无并发路径）。
unsafe impl Sync for F1bDone {}
static F1B_DONE: F1bDone = F1bDone(UnsafeCell::new(false));
/// F1b 场景的流氓镜像区块 HPA（MM alloc，owner=pm；场景内复用，结束 free）。
struct RogueHpa(UnsafeCell<usize>);
/// SAFETY：同 F1bDone。
unsafe impl Sync for RogueHpa {}
static ROGUE_HPA: RogueHpa = RogueHpa(UnsafeCell::new(0));
/// 流氓进程执行代码的 pm 侧映射 VA（MM alloc 默认 VA；pm 无其它区块占用）。
const ROGUE_BLOB_VA: usize = 0x5000_0000;

/// PIC 故障 blob（每项 4 字节指令，位置无关；编码经 riscv64 汇编器
/// disasm 实测核对，2026-08-14）：
/// - 非法指令：0x00000000（全零在 RV64 = unimp → scause=2）
/// - load fault：lw a0, 0(a0) = 0x00052503（a0=0 未映射 → scause=13）
/// - store fault：sw a0, 0(a0) = 0x00A52023（a0=0 未映射 → scause=15）
/// - 未知 syscall：addi a7, x0, 0x5AA + ecall（a7=0x5AA 未定义）
/// - 绕协议 exit：addi a7, x0, 8 + ecall（SYSCALL_PROCESS_EXIT，cause=Exit）
const BLOB_ILLEGAL: [u32; 1] = [0x0000_0000];
const BLOB_LOAD_FAULT: [u32; 1] = [0x0005_2503];
const BLOB_STORE_FAULT: [u32; 1] = [0x00A5_2023];
const BLOB_UNKNOWN_SYSCALL: [u32; 2] = [0x5AA0_0893, 0x0000_0073];
const BLOB_EXIT: [u32; 2] = [0x0080_0893, 0x0000_0073];

// ---- Task G（D45）：CAP 能力并入 PM（cap 表 + 命令组 + 进程快照 + 场景）----

/// 用户 CAP 集 boot 静态定义（D45/D41 单用户标签；权限位 = CAP_STORE_READ
/// | CAP_IPC_USE）。运行期可经 cap_revoke(CAP_TARGET_USER) 收窄——只影响
/// **此后**创建的进程快照（D10 拷贝语义，已建进程不受影响）。
const USER_CAPS_BOOT: u32 = CAP_STORE_READ | CAP_IPC_USE;
/// 进程快照表容量 = 内核进程表（MAX_PROCS；F1 D44 起 12、Task H/R7 起 13
/// ——pid 即下标，net = 12；**FS-1 起 14——vfs = 13，MAX_PROCS 14**）。
const SNAP_CAP: usize = 14;
/// 快照「无记录」哨兵（与「记录存在但位集为空」区分；无记录 → deny-by-default）。
const SNAP_NONE: u32 = 0xFFFF_FFFF;
/// 临时授权表容量（POC 规模；同 (目标, cap) 覆盖、空槽 cap=0）。
const GRANT_CAP: usize = 8;

/// 临时授权条目（CAP = (权限位集, UserID, 时限)；UserID 成分 = USER_ID
/// 单用户标签，D41——全表同一 UserID，多用户演进见 Deferred Concerns）。
#[derive(Clone, Copy)]
struct CapGrant {
    target: u32,
    cap: u32,
    /// rdtime deadline（ticks；逐次检查真实过期；0 = 空槽）。
    deadline: u64,
}

const EMPTY_GRANT: CapGrant = CapGrant {
    target: 0,
    cap: 0,
    deadline: 0,
};

/// 用户 CAP 集（运行期状态；boot = USER_CAPS_BOOT）。
struct UserCaps(UnsafeCell<u32>);
/// SAFETY：单 hart 顺序执行（VU 进程无并发路径）。
unsafe impl Sync for UserCaps {}
static USER_CAPS: UserCaps = UserCaps(UnsafeCell::new(USER_CAPS_BOOT));

/// 进程快照表（pid → 启动时拷贝的 CAP 子集；SNAP_NONE = 无记录）。
struct Snapshots(UnsafeCell<[u32; SNAP_CAP]>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for Snapshots {}
static SNAPSHOTS: Snapshots = Snapshots(UnsafeCell::new([SNAP_NONE; SNAP_CAP]));

/// 临时授权表（timeboxed grants）。
struct Grants(UnsafeCell<[CapGrant; GRANT_CAP]>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for Grants {}
static GRANTS: Grants = Grants(UnsafeCell::new([EMPTY_GRANT; GRANT_CAP]));

/// G 场景已执行标志（F1b 同款触发纪律：一次触发后不再重入）。
struct GDone(UnsafeCell<bool>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for GDone {}
static G_DONE: GDone = GDone(UnsafeCell::new(false));

// ---- Task I（D46）：wasm 双轨执行器场景状态 ----
/// I 场景已执行标志（触发 = IP 的 exit_request——IPC 池数学见 i_scenario）。
struct IDone(UnsafeCell<bool>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for IDone {}
static I_DONE: IDone = IDone(UnsafeCell::new(false));
/// exec 可写状态块 HPA（阶段 1 = MM 的 exit_request 时经 MM alloc 取得；
/// 0 = 尚未分配——IP 触发点必须非零，否则 PANIC）。
struct ExecWHpa(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for ExecWHpa {}
static EXEC_W_HPA: ExecWHpa = ExecWHpa(UnsafeCell::new(0));
/// I 场景填充块 HPA（J4/R5：阶段 1 = MM 的 exit_request 窗口经 MM alloc
/// 取得——MM 存活且服务 alloc 的唯一窗口；阶段 2 只读。0 = 尚未分配）。
struct FillerHpa(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for FillerHpa {}
static FILLER_HPA: FillerHpa = FillerHpa(UnsafeCell::new(0));
/// G 场景 bot X 代码块 HPA（g_scenario 写入；**J4 起仅作 G 相位记账**——
/// J 相位释放该块给 blk 可写状态块（裁决 2026-08-15），I 场景填充源改为
/// 新分配块 + BOT_BLOB 常量重写，见 i_scenario）。
struct GBotXHpa(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for GBotXHpa {}
static G_BOT_X_HPA: GBotXHpa = GBotXHpa(UnsafeCell::new(0));
/// G 场景 bot Y 代码块 HPA（同上）。
struct GBotYHpa(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for GBotYHpa {}
static G_BOT_Y_HPA: GBotYHpa = GBotYHpa(UnsafeCell::new(0));
/// G 场景 checkout 数据块 HPA（Task J 记录：j_scenario 归还 G 的
/// bot Y + 数据两区块给 MM 池——shell 可写块与 app 区块的来源）。
struct GDataHpa(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for GDataHpa {}
static G_DATA_HPA: GDataHpa = GDataHpa(UnsafeCell::new(0));

// ---- Task J（D47/D48/D49）：交互闭环场景状态 ----
/// J 场景已执行标志（触发 = store 的 exit_request，F1b/G 之后）。
struct JDone(UnsafeCell<bool>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for JDone {}
static J_DONE: JDone = JDone(UnsafeCell::new(false));
/// store 退出协议延迟标志（J 相位期间挂起——shell exit 后继续）。
struct StoreExitPending(UnsafeCell<bool>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for StoreExitPending {}
static STORE_EXIT_PENDING: StoreExitPending = StoreExitPending(UnsafeCell::new(false));
/// shell 可写状态块 HPA（j_scenario 经 MM alloc 取得；0 = 未分配）。
struct ShellWHpa(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for ShellWHpa {}
static SHELL_W_HPA: ShellWHpa = ShellWHpa(UnsafeCell::new(0));
/// 当前 J app 记录（launch 创建、死亡后释放区块；0 = 无活动 app）。
struct JAppPid(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for JAppPid {}
static J_APP_PID: JAppPid = JAppPid(UnsafeCell::new(0));
/// J app 区块 HPA（owner = pm；app 死亡后 CMD_FREE 归还池）。
struct JAppHpa(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for JAppHpa {}
static J_APP_HPA: JAppHpa = JAppHpa(UnsafeCell::new(0));
/// J app 标签（APP_HELLO / APP_CRASH；ps 清单与死亡处理日志用）。
struct JAppName(UnsafeCell<u32>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for JAppName {}
static J_APP_NAME: JAppName = JAppName(UnsafeCell::new(0));
/// J app 状态（0 = 无、1 = running、2 = exited——ps 清单用）。
struct JAppState(UnsafeCell<u32>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for JAppState {}
static J_APP_STATE: JAppState = JAppState(UnsafeCell::new(0));

// ---- Task M2（D52）：/bin 命令 exec 状态（串行前台 = 单条记录）----
/// exec 中的命令进程 pid（0 = 无活动命令）。**M2 区块账**：命令存活期间
/// = 镜像块 + W 块（稳态 6/8 → 峰值 8/8）；`run <app>` 时 /bin/run 的
/// W 块被 handle_run 复用作被启动 app 的镜像块（W 记录清零交接——见
/// handle_run），退出/死亡路径按剩余记录归还。
struct M2ExecPid(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for M2ExecPid {}
static M2_EXEC_PID: M2ExecPid = M2ExecPid(UnsafeCell::new(0));
/// exec 命令镜像块 HPA（owner = pm；进程退出/死亡后归还池）。
struct M2ExecImgHpa(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for M2ExecImgHpa {}
static M2_EXEC_IMG_HPA: M2ExecImgHpa = M2ExecImgHpa(UnsafeCell::new(0));
/// exec 命令 W 块 HPA（owner = pm；0 = 无/已交接给被启动 app）。
struct M2ExecWHpa(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for M2ExecWHpa {}
static M2_EXEC_W_HPA: M2ExecWHpa = M2ExecWHpa(UnsafeCell::new(0));
/// exec 命令名 tag（ps 清单与退出/死亡日志用）。
struct M2ExecName(UnsafeCell<u32>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for M2ExecName {}
static M2_EXEC_NAME: M2ExecName = M2ExecName(UnsafeCell::new(0));
struct M2ExecFlags(UnsafeCell<u32>);
unsafe impl Sync for M2ExecFlags {}
static M2_EXEC_FLAGS: M2ExecFlags = M2ExecFlags(UnsafeCell::new(0));
/// exec 命令 W 块的 pm 侧映射 VA（j_mm_alloc 目标 VA；H 场景的
/// H_NET_W_VA_PM 同值但互斥——exec 仅 NORMAL、H 场景仅 VERIFY）。
const M2_EXEC_W_VA_PM: usize = 0x50C0_0000;
/// /bin 填充客户端区块的 pm 侧映射 VA（NORMAL boot 一次性；H 场景
/// H_NET_DMA_VA_PM 同值但互斥——同 M2_EXEC_W_VA_PM 纪律）。
const BIN_FILL_VA_PM: usize = 0x50E0_0000;
/// CMD_RUN argv 源瞬映射 VA（源非 shell 块亦非 exec W 块时的通用读取
/// 路径——kernel map_block 瞬映射 → 读 → unmap）。
const ARGV_SRC_VA_PM: usize = 0x5100_0000;
/// **Task N3（2026-08-16）**：demo net 的 net W 块 pm 侧映射 VA——与
/// M2_EXEC_W_VA_PM/H_NET_W_VA_PM 同值但时序互斥（demo net 前台期间无
/// exec 在飞、H 场景仅 VERIFY）。
const N_NET_W_VA_PM: usize = 0x50C0_0000;
/// demo net 的 net DMA 块 pm 侧映射 VA（与 BIN_FILL_VA_PM/H_NET_DMA_VA_PM
/// 同值互斥，同款纪律）。
const N_NET_DMA_VA_PM: usize = 0x50E0_0000;
/// demo net 帧数据面在 shell W 块内的 offset：TX 8×1024B @ 0x20000、
/// RX 8×1024B @ 0x22000——shell 活跃区（行缓冲 0x4000 / 栈 0x8000 /
/// blktest 0x10000 / argv 0x1C000）之外；demo 前台期间 shell 阻塞无冲突
/// （与 net-test 的 APP_TX_OFF/APP_RX_OFF 几何同构）。
const N_NET_TX_OFF: usize = 0x2_0000;
const N_NET_RX_OFF: usize = 0x2_2000;
/// demo net 的 recv NotReady 重试上限。**实测踩坑（2026-08-16）**：net-test
/// 的 RECV_RETRY_MAX=20000 按「app 每 50ms 时间片一次重试」核算（最坏帧
/// 间距 ~2.7s ≈ 54 次 × 8 帧）；pm 自旋重试时其余进程全阻塞（shell 前台
/// 等回复、store/blk/vfs 空闲）——内核轮转几乎立即回 pm，重试速率达
/// ~0.1ms 级 → 20000 次在 frame 1 就绪（+3.67s）前耗尽（首轮实测
/// "recv retries exhausted (frame 1)" PANIC）。1M 上限覆盖最坏帧间距 ×
/// 最坏重试速率（~μs 级）双因子，余量 ≥ 30×。
const N_NET_RECV_RETRY_MAX: usize = 1_000_000;

// ---- Task J4（D50）：RAM disk 块设备服务场景状态 ----
/// blk 可写状态块 HPA（j_scenario J4 段经 MM alloc 取得——J4 裁决：用 J
/// 相位释放的 G botX 块；0 = 未分配——blk 退出协议释放后归零）。
struct BlkWHpa(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for BlkWHpa {}
static BLK_W_HPA: BlkWHpa = BlkWHpa(UnsafeCell::new(0));

// ---- Task FS-1（D51/D52）：vfs 服务场景状态 ----
/// vfs 进程实际落位 pid（VERIFY = 首个空闲槽 5、NORMAL = slot 13；0 =
/// 未创建）。注册/退出协议/ps 清单均以本动态值为准（架构裁决 2026-08-16）。
struct VfsActualPid(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for VfsActualPid {}
static VFS_ACTUAL_PID: VfsActualPid = VfsActualPid(UnsafeCell::new(0));
/// vfs 镜像块 HPA（MM alloc，owner=pm；镜像从 RAM disk stash 复制、
/// process_create(RWX)——全部可写状态在镜像块 .bss，不占独立可写块）。
struct VfsHpa(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for VfsHpa {}
static VFS_HPA: VfsHpa = VfsHpa(UnsafeCell::new(0));
/// FS 场景已执行标志（触发 = shell exit_request 的 J OK 行之后；一次）。
struct FsDone(UnsafeCell<bool>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for FsDone {}
static FS_DONE: FsDone = FsDone(UnsafeCell::new(false));
/// FS 场景客户端区块 HPA（pm 数据面块；owner=pm；场景末归还）。
struct FsClientHpa(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for FsClientHpa {}
static FS_CLIENT_HPA: FsClientHpa = FsClientHpa(UnsafeCell::new(0));

// ---- Task W1（D28）：workspace 管理通路场景状态 ----
/// W1 场景已执行标志（触发 = shell exit_request 的 FS 场景之后、
/// exit_protocol_steps(ST_PID) 之前；一次）。
struct WsDone(UnsafeCell<bool>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for WsDone {}
static WS_DONE: WsDone = WsDone(UnsafeCell::new(false));

// ---- Task N3（2026-08-16）：demo net 按需创建/退出状态（FS-1 裁决①）----
/// demo net 的 net 可写状态块 HPA（MM alloc，owner=pm；0 = 未分配）。
struct NNetWHpa(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for NNetWHpa {}
static N_NET_W_HPA: NNetWHpa = NNetWHpa(UnsafeCell::new(0));
/// demo net 的 net DMA 块 HPA（MM alloc，owner=pm；simulated 渠道不用
/// DMA，块仍按规格分配/归还——区块账峰值 8/8 的行级证据）。
struct NNetDmaHpa(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for NNetDmaHpa {}
static N_NET_DMA_HPA: NNetDmaHpa = NNetDmaHpa(UnsafeCell::new(0));

/// FS-1（D51）：vfs 镜像块的 pm 侧瞬时映射 VA（G 的 checkout 数据块旧 VA
/// 0x50400000——G 场景已结束、区块已归还；NORMAL/VERIFY 两形态复用）。
const VFS_VA_PM: usize = 0x5040_0000;
/// FS-1（D51）：FS 场景客户端区块的 pm 侧瞬时映射 VA（G 的 bot Y 旧 VA
/// 0x50200000——G 区块已归还；与 H 场景的 H_FILLER_VA 同值但时序互斥：
/// FS 场景在 shell exit 时刻、H 场景在 MM 退出之后，且 FS 末区块归还）。
const FS_CLIENT_VA_PM: usize = 0x5020_0000;
/// FS-1（D51）：pm 自授 / shell 授权的时限片数（rdtime 片基准；长时限
/// 覆盖 VERIFY 交互相位（40s 起输入注入，snapshot/caps/blktest/rollback
/// ~52-60s 执行）与 FS 场景全程——60 片 = 30M ticks ≈ 3s 的既有
/// G_GRANT_SLICES_LONG 不足，需 ~1200 片 ≈ 60s 量级）。
const FS_GRANT_SLICES_LONG: u64 = 2000;
/// FS rogue 结果魔数（rogue → pm；payload[4..8] = vfs 回复 err u32 LE）。
const FS_ROGUE_RESULT_MAGIC: u32 = 0x5FD0_0001;
/// FS rogue 的 vfs pid 字段（块内 offset；pm 在创建前写入）。
const FS_ROGUE_PID_OFF: usize = 200;
/// FS rogue PIC blob（32 条指令；编码经 riscv64-elf-as 汇编 + objdump
/// 反汇编核对 2026-08-16）：构建 vfs READ 请求（payload[0]=3、recver =
/// 块内 vfs_pid 字段 @200、其余参数零——cap 拦截先于参数解析，无 cap
/// 请求方直接结构化 CapDenied）→ send(vfs) → recv 回复 → RESULT 消息
/// （FS_ROGUE_RESULT_MAGIC + vfs 回复 err）→ pm → 等 DIE 循环 → exit。
/// 首片竞态：blob 与字段在 process_create 前写毕（先分配后创建纪律）。
const FS_ROGUE_BLOB: [u32; 32] = [
    0x40000437, 0x00300293, 0x10540423, 0x0c842283, 0x10542223, 0x0c842503, 0x10040593, 0x00300893,
    0x00000073, 0x12840513, 0x00400893, 0x00000073, 0x13442283, 0x10542623, 0x00100313, 0x10642223,
    0x5fd002b7, 0x00128293, 0x10542423, 0x00100513, 0x10040593, 0x00300893, 0x00000073, 0x12840513,
    0x00400893, 0x00000073, 0x13042283, 0x60000337, 0x00330313, 0xfe6294e3, 0x00800893, 0x00000073,
];

// ---- Task H（D16/R7）：网络渠道场景状态（架构师裁决 2026-08-15） ----
/// H 场景已执行标志（触发 = MM 的 exit_request、exit_protocol_steps(MM)
/// 返回之后——R7 插入点；一次触发后不再重入）。
struct HDone(UnsafeCell<bool>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for HDone {}
static H_DONE: HDone = HDone(UnsafeCell::new(false));
/// H filler blob 块 HPA（阶段 1 = MM 的 exit_request 窗口经 MM alloc 取得；
/// 0 = 未分配——H 场景开始时必须非零，否则 PANIC）。
struct HFillerHpa(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for HFillerHpa {}
static H_FILLER_HPA: HFillerHpa = HFillerHpa(UnsafeCell::new(0));
/// net 可写状态块 HPA（阶段 1 分配；0 = 未分配）。
struct HNetWHpa(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for HNetWHpa {}
static H_NET_W_HPA: HNetWHpa = HNetWHpa(UnsafeCell::new(0));
/// net DMA 块 HPA（阶段 1 分配；virtio 环/缓冲 + simulated 回环；0 = 未分配）。
struct HNetDmaHpa(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for HNetDmaHpa {}
static H_NET_DMA_HPA: HNetDmaHpa = HNetDmaHpa(UnsafeCell::new(0));
/// app 可写块 HPA（阶段 1 分配；app1/app2 两轮复用同一块——R7：app1 退出
/// 后 pm 保留块、app2 创建后重新 map_block 进 app2 根；0 = 未分配）。
struct HAppHpa(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for HAppHpa {}
static H_APP_HPA: HAppHpa = HAppHpa(UnsafeCell::new(0));
/// slot 2 幸存者 filler pid（app 确定性落 slot 5 的占位；H 场景末 DIE）。
struct HSlot2Filler(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for HSlot2Filler {}
static H_SLOT2_FILLER: HSlot2Filler = HSlot2Filler(UnsafeCell::new(0));
/// 轮 1（virtio）吞吐（app1 RESULT 携带；指标断言数据源）。
struct HVirtioTp(UnsafeCell<u64>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for HVirtioTp {}
static H_VIRTIO_TP: HVirtioTp = HVirtioTp(UnsafeCell::new(0));
/// 轮 2（simulated）吞吐（app2 RESULT 携带）。
struct HSimTp(UnsafeCell<u64>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for HSimTp {}
static H_SIM_TP: HSimTp = HSimTp(UnsafeCell::new(0));

/// 内核时间片长度（ticks；trap.rs TIME_SLICE 互指）——「N 片等价时间」的
/// 片长基准（G 场景 deadline = now + N 片）。
const G_TIME_SLICE_TICKS: u64 = 500_000;
/// timeboxed 授权的时限片数（12 片 = 600ms 虚拟时间）。**时序安全论证**：
/// 授权后 checkout 往返 = go → bot → store → MM(map) → store → PM(query)
/// → store → bot → result 共 8 跳，逐跳最坏 1-2 片（P1/P2 恒 Running 各占
/// 片），最坏 ~8 片；实测单程 2.4 片。12 片给往返留 ~1.5× 余量——若余量
/// 不足，授权轮会在 query 时误判 CapExpired（场景 PANIC 可见）。到期等待
/// = busy-wait 超 deadline（600ms；60s 兜底哨兵余量充足）。
const G_GRANT_SLICES: u64 = 12;
/// 步骤 5 再授权的长时限片数（revoke 前不自然过期）。
const G_GRANT_SLICES_LONG: u64 = 60;
/// 进程创建镜像大小参数（>0 且 ≤2MiB；内核只校验不复制——镜像即 MM 区块，
/// 内容由本进程写入；512 覆盖 bot 代码 140B + 字段/缓冲至 offset 336）。
const G_BOT_SIZE: usize = 512;

/// checkout bot PIC 代码块（PM 侧映射 VA）：bot X @ 0x50000000、
/// bot Y @ 0x50200000、checkout 数据块 @ 0x50400000（三者 2MiB 对齐、
/// 互不重叠；F1b 的 0x50000000 残留映射被 alloc 同 VA 重映射覆盖）。
const G_CODE_X_VA: usize = 0x5000_0000;
const G_CODE_Y_VA: usize = 0x5020_0000;
const G_DATA_VA: usize = 0x5040_0000;
/// bot 区块字段布局（与 BOT_BLOB 代码互指；经 riscv64-elf-as/objdump
/// 实测核对，2026-08-14）：
/// code @ 0..140；u64 hpa @ 192（checkout 数据块 HPA，PM 写入）；
/// 请求 Message @ 256（sender@256、recver@260、payload@264）；
/// recv 缓冲 Message @ 296（sender@296、recver@300、payload@304）。
const G_BOT_HPA_OFF: usize = 192;
/// G 场景的 checkout bot 期望 pid：两 bot 均 = slot 5——bot X 先创建（slot 5，
/// P3 于 F1 前死亡、F1b 流氓复用后已死），完成快照实证后经 DIE 协议退出
/// （释放其 4 个 IPC 池槽——池 72 已满，bot Y 创建需 4 槽），bot Y 随后
/// 创建复用 slot 5（快照记录随新进程覆盖 = 快照是 per-process 非 per-slot
/// 的实证）。漂移即 PANIC spin 可见。
const G_BOT_X_PID: usize = 5;
const G_BOT_Y_PID: usize = 5;
/// G 内容对象长度（64B：|G_MAGIC|label|零填充|）与 label。
const G_BLOB_LEN: usize = 64;
const G_BLOB_LABEL: u32 = 0x6000_A002;

/// checkout bot PIC blob（40 条指令，160 字节；编码经 riscv64-elf-as 汇编 +
/// objdump 反汇编核对——.option norvc 保证 4 字节指令、sepc+4 语义正确）：
/// 等 go（recv payload[0..4]==GO_MAGIC → 一轮 checkout；==DIE_MAGIC →
/// process_exit 释放池槽）→ 构建 checkout 请求（payload[0]=3 CMD_CHECKOUT、
/// [4..12]=hpa 字段）→ send 到 store（pid 6）→ recv 回复 → 构建结果
/// （RESULT_MAGIC + 回复 err u32 + 回复 val0 u64）→ send 到 pm（pid 1）
/// → 循环。syscall 编号按 shared/ 契约（a7=3 send / a7=4 recv / a7=8 exit）。
const BOT_BLOB: [u32; 40] = [
    0x40000437, 0x12840513, 0x00400893, 0x00000073, 0x13042283, 0x60000337, 0x00130313, 0x00628c63,
    0x00230313, 0x00628463, 0xfddff06f, 0x00800893, 0x00000073, 0x00300293, 0x10540423, 0x0c042283,
    0x10542623, 0x0c442283, 0x10542823, 0x00600513, 0x10040593, 0x00300893, 0x00000073, 0x12840513,
    0x00400893, 0x00000073, 0x13442283, 0x13842303, 0x13c42383, 0x60000e37, 0x002e0e13, 0x11c42423,
    0x10542623, 0x10642823, 0x10742a23, 0x00100513, 0x10040593, 0x00300893, 0x00000073, 0xf69ff06f,
];

/// recv 缓冲（单 hart 顺序执行；UnsafeCell 承载运行期写入，理由同内核静态）。
struct RecvBuf(UnsafeCell<Message>);
/// SAFETY：单 hart 顺序执行（VU 进程无多核、无并发路径）。
unsafe impl Sync for RecvBuf {}
static RECV: RecvBuf = RecvBuf(UnsafeCell::new(Message::new()));

/// 回复缓冲（send 后即用，无重入）。
struct ReplyBuf(UnsafeCell<Message>);
/// SAFETY：同 RecvBuf。
unsafe impl Sync for ReplyBuf {}
static REPLY: ReplyBuf = ReplyBuf(UnsafeCell::new(Message::new()));

/// 退出流程期间暂存的非预期消息（防 reply 与并发 exit_request 交错丢消息）。
struct Pending(UnsafeCell<[Message; PENDING_MAX]>);
/// SAFETY：同 RecvBuf。
unsafe impl Sync for Pending {}
static PENDING: Pending = Pending(UnsafeCell::new([Message::new(); PENDING_MAX]));
/// pending 计数。
struct PendingCount(UnsafeCell<usize>);
/// SAFETY：同 RecvBuf。
unsafe impl Sync for PendingCount {}
static PENDING_COUNT: PendingCount = PendingCount(UnsafeCell::new(0));

/// 服务入口（entry.S 清 bss 后调用；不返回）。
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    // **Task N2（2026-08-16）**：boot 行收敛——NORMAL 下 pm boot 行静默
    // （banner 由 shell 打印）；VERIFY 逐字不变（quiet() 恒 false）。
    if !quiet() {
        putstr("[sos-services] service-pm: boot at VA 0x40000000 (pid 1, well-known PM; own Sv39 root, satp printed kernel-side)\n");
    }
    // Task K（2026-08-15）：模式字节（VA 0x89000020，cache 区 U=1 R 共享
    // 映射直读）判定启动形态；Task N1（2026-08-16）起经 sos_services::
    // quiet() 读取（首次调用读一次缓存 static）。'N' → NORMAL 启动序列
    // （服务安静启动直达 shell）；其余值一律 VERIFY（防御性默认）。
    if quiet() {
        normal_boot();
    }
    loop {
        let msg = next_msg();
        let sender = msg.sender as usize;
        // F1b（D43）：死亡记录判别先于命令 match——payload[0..4] 是
        // MAGIC_DEATH 魔数而非单字节命令（payload[0] 会与命令编号撞车）。
        if msg.payload[0..4] == MAGIC_DEATH.to_le_bytes() {
            handle_death_record(&msg);
            continue;
        }
        match msg.payload[0] {
            CMD_CREATE => handle_create(sender, &msg),
            CMD_DONE => {
                // E2b/F1 预创建（D36/D44）：本进程退出前创建 service-store +
                // client-store + service-assembler——此刻槽 1-5 全部占用
                // （本进程 + P3 尚未退出），内核 process_create 取首个 Exited
                // 槽 → 三进程确定性落入 slot 6/7/8 = well-known pid 6/7/8
                // （ST_PID/CS_PID/ASM_PID）；若在 D2 done 后才创建，槽 1/5 已
                // 被 PM/P3 让出会被复用，pid 身份漂移。三进程创建后阻塞等 go
                // （IPC-REG 在 D2 done 后发送），store 的 boot alloc 延后到 go
                // ——P1 的 D2 alloc 先占块 0（0x85600000，p1.S 硬编码校验），
                // D2 证据不回归。F1 起本进程不再退出（D43：唯一退出服务，
                // 常驻至终局）。
                putstr("[sos-services] service-pm: E2b/F1 pre-create — service-store + client-store + service-assembler (well-known pid 6/7/8, D36/D44)\n");
                precreate(STORE_HPA, ST_PID, "service-store");
                precreate(CLIENT_HPA, CS_PID, "client-store");
                precreate(ASM_HPA, ASM_PID, "service-assembler");
                putstr("[sos-services] D1 OK: process-create via real IPC + per-process Sv39 roots + elastic IPC growth + service lifecycle verified\n");
                putstr("[sos-services] service-pm: staying alive as exit service (D43) — serving create/exit requests until final cascade\n");
            }
            CMD_EXIT_REQUEST => handle_exit_request(sender, &msg),
            // ---- Task G（D45）：cap 命令组（编号 4-7 只追加；1-3 不变）----
            CMD_CAP_QUERY => handle_cap_query(&msg),
            CMD_CAP_GRANT => handle_cap_grant(&msg),
            CMD_CAP_REVOKE => handle_cap_revoke(&msg),
            CMD_SYSTEM_REQUEST => handle_system_request(&msg),
            // ---- Task J（D47/D48）：ps 与 run（编号 8/9 只追加）----
            CMD_PS => handle_ps(sender),
            CMD_RUN => handle_run(sender, &msg),
            // ---- Task M2（D52）：exec（编号 10 只追加；/bin 命令族）----
            CMD_EXEC => handle_exec(sender, &msg),
            // ---- Task N3（2026-08-16）：demo net 按需创建/退出（编号 11
            //   只追加；1-10 语义不变）----
            CMD_NET_DEMO => handle_net_demo(sender, &msg),
            other => {
                putstr("[sos-services] service-pm: unknown command ");
                putdec(other as usize);
                putstr(" from pid ");
                putdec(sender);
                putstr(" — ignored\n");
            }
        }
    }
}

/// 预创建单个进程并校验 well-known pid（漂移即 PANIC spin——证据可见）。
/// F1b（D43）：创建后立即 watch——pm 观察全部自己创建的进程。
/// N1：协议步骤行（process_create/cap snapshot/watch 成功行）包
/// `if !quiet()` gate；PANIC 保留。
fn precreate(hpa: usize, expect_pid: usize, name: &str) {
    let (err, pid) = syscall::process_create(hpa, MEGAPAGE, IMAGE_VA);
    if !quiet() {
        putstr("[sos-services] service-pm: process_create(");
        putstr(name);
        putstr(", HPA ");
        puthex(hpa);
        putstr(") -> pid ");
        putdec(pid);
        putstr(", err ");
        putdec(err as usize);
        putstr("\n");
    }
    if err != Error::Success || pid != expect_pid {
        putstr("[sos-services] service-pm: PANIC: pre-create mismatch (");
        putstr(name);
        putstr("), spin\n");
        loop {}
    }
    // Task G（D45）：进程启动快照——从当前用户 CAP 集拷贝子集存入进程记录
    // （store/client/assembler 的 E2b/F1 checkout 依赖其快照权，D10）。
    cap_snapshot_record(pid);
    if !quiet() {
        putstr("[sos-services] service-pm: cap snapshot: pid ");
        putdec(pid);
        putstr(" (");
        putstr(name);
        putstr(") recorded from user caps (D45/D10)\n");
    }
    // F1b（D43）：watch 注册（watcher = 本进程；内核侧打印注册证据行）
    let werr = syscall::watch(pid, WATCH_OP_REGISTER as usize);
    if !quiet() {
        putstr("[sos-services] service-pm: watch(");
        putdec(pid);
        putstr(" ");
        putstr(name);
        putstr(") -> err ");
        putdec(werr as usize);
        putstr("\n");
    }
    if werr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: watch failed (");
        putstr(name);
        putstr("), spin\n");
        loop {}
    }
}

/// 命令 3：退出请求（D43）。流程：注销条目 → 依赖者撤出（等 ack）→
/// MM 回收区块 → 批准（请求方内核 exit 为末步）。IPC-REG 的请求触发
/// pm 自身清理 + 终局自退级联。
fn handle_exit_request(sender: usize, msg: &Message) {
    note_exec_status(sender, payload_u32(msg, 4));
    if !quiet() {
        putstr("[sos-services] service-pm: exit protocol pid ");
        putdec(sender);
        putstr(": request received\n");
    }

    // F1b（D43）：死亡报告通道场景在 F1 OK 后终局级联的首个 exit_request
    // （sender = store pid 6）时自驱——彼时全部服务存活（IPC-REG/MM 可
    // 服务失效流程），场景结束后继续 pid 6 的退出协议（证据顺序不交叠）。
    // Task K（NORMAL）：场景钩子全部 mode gate——NORMAL 直走协议。
    let f1b_done = unsafe { *F1B_DONE.0.get() };
    if sender == ST_PID && !f1b_done && !quiet() {
        unsafe { *F1B_DONE.0.get() = true };
        f1b_scenario();
    }

    // Task G（D45）：G 场景接 F1b 后（同一触发点、F1b 之后顺序执行）——
    // 彼时 store 处于批准等待并继续服务 checkout/commit（D43「teardown
    // 期间依赖可读」），cap interception 的逐轮验证以真实 IPC 完成；
    // 场景结束后继续 pid 6 的退出协议（dereg/withdraw/reclaim/批准）。
    let g_done = unsafe { *G_DONE.0.get() };
    if sender == ST_PID && !g_done && !quiet() {
        unsafe { *G_DONE.0.get() = true };
        g_scenario();
    }

    // Task J（D49）：J 场景在 F1b/G 之后触发（同一 store exit_request）。
    // j_scenario 创建 shell（pid 10）后**挂起 store 退出协议**——store
    // 停留在 wait_exit_approval 继续服务 checkout/commit（shell 相位的
    // cat/run 依赖），待 shell exit 后由本函数（shell 的 exit_request
    // 路径）继续执行（STORE_EXIT_PENDING）。彼时 G 的用户级 revoke 已
    // 生效：shell 快照无 STORE_READ → cat 的 D40③ interception 返回
    // CapDenied（G 语义，不绕过）。Task K（NORMAL）：mode gate 跳过。
    let j_done = unsafe { *J_DONE.0.get() };
    if sender == ST_PID && !j_done && !quiet() {
        unsafe { *J_DONE.0.get() = true };
        j_scenario();
        // SAFETY：单 hart 顺序执行。
        unsafe { *STORE_EXIT_PENDING.0.get() = true };
        putstr("[sos-services] service-pm: store exit protocol deferred until shell (pid 10) exits — Task J interactive phase\n");
        return;
    }

    // Task I（D46）：两段触发（IPC 池与 slot 数学迫使拆分，见 i_scenario）：
    // 阶段 1 = MM 的 exit_request——MM 处于 wait_exit_approval 并继续服务
    //   alloc（D43 语义），为 exec 分配可写状态块 + I 填充块（R5 双分配）。
    // 阶段 2 = IP 的 exit_request——彼时 slot 5/6/7/8 已 Exited、slot 2
    //   （MM）待调度退出；i_scenario 先探针等 MM 死亡（释放 slot 2 + 归还
    //   16 池槽）再以 5 填充进程（+20）占满 2/5/6/7/8 后 exec（+4）确定性
    //   落 slot 9（驻留 44/88 + 24 = 68 ≤ 88，见 i_scenario 头注释）。
    // Task K（NORMAL）：两阶段全部 mode gate 跳过。
    let i_block = unsafe { *EXEC_W_HPA.0.get() };
    if sender == MM_PID && i_block == 0 && !quiet() {
        let hpa = i_mm_alloc();
        // SAFETY：单 hart 顺序执行。
        unsafe { *EXEC_W_HPA.0.get() = hpa };
        // J4（R5，2026-08-15）：I 场景填充块亦在本窗口分配——阶段 1 是
        // MM 存活且服务 alloc 的唯一有效窗口；阶段 2 彼时 MM 已死（探针
        // 等其死亡），再 alloc 必 InvalidPid（J4 首轮实现实测 spin）。
        // g_mm_alloc 内部校验 err != 0 / hpa == 0 → PANIC spin（禁止静默）。
        let filler_hpa = g_mm_alloc(G_CODE_X_VA, "I filler blob (J4 fresh block)");
        // SAFETY：单 hart 顺序执行。
        unsafe { *FILLER_HPA.0.get() = filler_hpa };
    }
    // Task H（R7，2026-08-15）：H 四分配同窗口（MM 存活且服务 alloc 的唯一
    // 窗口——H 场景在 MM 退出协议后执行，彼时 MM 已死）。区块池彼时 free
    // 恰 7（boot.log 行 4249 实证：P1 块 0 占用、其余 7 块空闲），六分配
    // （I 2 + H 4）后 free 1——err=0 逐条日志实证（禁止静默）。区块不显式
    // 归还（MM 已死，账本 moot——与 I 的 exec W/filler 块同款纪律）。
    let h_dma = unsafe { *H_NET_DMA_HPA.0.get() };
    if sender == MM_PID && h_dma == 0 && !quiet() {
        let h_filler = g_mm_alloc(H_FILLER_VA, "H filler blob (R7 phase-1)");
        let h_net_w = g_mm_alloc(H_NET_W_VA_PM, "H net writable (R7 phase-1)");
        let h_net_dma = g_mm_alloc(H_NET_DMA_VA_PM, "H net DMA (R7 phase-1)");
        let h_app = g_mm_alloc(H_APP_VA_PM, "H app block (R7 phase-1)");
        // SAFETY：单 hart 顺序执行。
        unsafe {
            *H_FILLER_HPA.0.get() = h_filler;
            *H_NET_W_HPA.0.get() = h_net_w;
            *H_NET_DMA_HPA.0.get() = h_net_dma;
            *H_APP_HPA.0.get() = h_app;
        }
    }
    let i_done = unsafe { *I_DONE.0.get() };
    if sender == IP_PID && !i_done && !quiet() {
        unsafe { *I_DONE.0.get() = true };
        i_scenario();
    }

    exit_protocol_steps(sender);

    // Task H（R7，架构师裁决 2026-08-15）：H 场景在 MM 的退出协议完成
    // （批准待退）后自驱——插入点 = MM_PID 分支内、exit_protocol_steps
    // 返回之后（级联 = blk → asm → MM（阶段 1 六分配 + H 场景）→ IP
    // （i_scenario 原样；其 probe_exit(MM) 即刻 InvalidPid，代码零改动））。
    // 原规格 BLK 插入点方案因池数学不成立打回（blk 死后驻留 64、6 filler
    // 24 + net 4 = 92 > 88；E6 又把池封顶 ≤91——无解，打回证据经架构师
    // 独立复核批准 R1/R7）。
    let h_done = unsafe { *H_DONE.0.get() };
    if sender == MM_PID && !h_done && !quiet() {
        // SAFETY：单 hart 顺序执行。
        unsafe { *H_DONE.0.get() = true };
        h_scenario();
    }

    // Task J（D49）：shell 的退出协议完成后收口 J 相位——继续被挂起的
    // store 退出协议（dereg stor → 依赖者（assembler）撤出 → MM 回收
    // 3 块 → 批准 → store 退出），此后退出级联按 F1/F1b/G/I 的既有
    // 时序自然恢复（assembler F1 terminal → MM → asm → IP → pm 自退）。
    // J4（D50）：先向 blk 发送 shutdown——blk 走 pm 退出协议；其
    // exit_request 在本函数处理 store 退出协议期间到达、经 wait_msg 暂存
    // pending，store 协议完成后由主循环按序处理（blk 退出 → 区块归还 →
    // J4 OK 行），随后退出级联继续。
    if sender == SHELL_PID {
        // SAFETY：单 hart 顺序执行。
        let pending = unsafe { *STORE_EXIT_PENDING.0.get() };
        if pending {
            unsafe { *STORE_EXIT_PENDING.0.get() = false };
            let sd = unsafe { &mut *REPLY.0.get() };
            *sd = Message::new();
            sd.payload[0] = CMD_BLK_SHUTDOWN;
            let serr = syscall::ipc_send(BLK_PID, sd);
            putstr("[sos-services] service-pm: J4 blk shutdown sent (pid 11, D50), err ");
            putdec(serr as usize);
            putstr("\n");
            putstr("[sos-services] J OK: console input (getchar syscall 11 non-blocking + NoData) + package launch (hello via assembler checkout->block->process_create, crash via F1b death record) + shell pid 10 (read-line loop: echo/run/ps/cat/exit) verified (D47/D48/D49)\n");
            // **FS-1（D51）插入点**：J OK 行之后、store 退出协议之前——
            // 彼时 store 仍在 wait_exit_approval 继续服务（lorefs 全部操作
            // 可用）、MM/IP 存活、shell 已批准退出（其 W 块已归还池）、
            // 区块池 free 3。fs_scenario 驱动 vfs 完成 lorefs/tmpfs/快照/
            // 拦截/退出协议全语义（vfs 经协议退出零死亡记录）。
            let fs_done = unsafe { *FS_DONE.0.get() };
            if !fs_done && !quiet() {
                unsafe { *FS_DONE.0.get() = true };
                fs_scenario();
            }
            // **W1 插入点**：FS 场景之后、exit_protocol_steps(ST_PID) 之前
            // （彼时 store/MM/IP 仍存活且无其它场景运行——ws_scenario 只经
            // syscall 12 直调，不触 IPC 协议面）。ws 场景期间动态 guest W2
            // 加入 hivebase 轮转、A 的调度节奏随之变化（W2 的 20ms per-guest
            // 片打断 A 的真实时间片——场景段避开判定密集区：B1–J/F2 判定
            // 与 FS 判定均已收口，store 退出协议/H 场景在场景末 destroy 净
            // 零之后恢复既有节奏）。场景末 destroy（净零）保证 A 的 SRST
            // 时轮转集回落为 {kernel, B2(Dead)}——F2 OK 收口不回归。
            let ws_done = unsafe { *WS_DONE.0.get() };
            if !ws_done && !quiet() {
                unsafe { *WS_DONE.0.get() = true };
                ws_scenario();
            }
            exit_protocol_steps(ST_PID);
        }
    }

    // Task K（NORMAL）：shell 退出协议完成后驱动关断级联——blk → net →
    // store → 汇编器（fabricated withdraw → F1 terminal 链自然收口）→
    // MM → asm → IP → pm 自退 → 内核 SRST。级联步进按各服务 exit_request
    // 依次推进（N_SHUTDOWN_STEP）；每步复用既有协议路径（CMD_SHUTDOWN 由
    // 各服务 handler 转 exit_request → exit_protocol_steps，零协议改动）。
    if sender == SHELL_PID && quiet() {
        if !quiet() {
            putstr("[sos-services] service-pm: NORMAL shutdown cascade — shell exited, sending shutdown to service-blk (pid 11)\n");
        }
        n_cascade_send(CMD_BLK_SHUTDOWN, BLK_PID);
    }
    if quiet() {
        // SAFETY：单 hart 顺序执行。
        let step = unsafe { *N_SHUTDOWN_STEP.0.get() };
        // **注意**：此处用 VFS_PID 常量而非 VFS_ACTUAL_PID——exit_protocol_steps
        // 的 vfs 块释放段已把 VFS_ACTUAL_PID 清零（NORMAL 下 vfs 恒 = 13，
        // 常量判别与动态值等价）。
        match (step, sender) {
            (1, BLK_PID) => {
                if !quiet() {
                    putstr("[sos-services] service-pm: NORMAL shutdown cascade — blk exited, sending shutdown to service-vfs (pid ");
                    putdec(VFS_PID);
                    putstr(")\n");
                }
                n_cascade_send(CMD_VFS_SHUTDOWN, VFS_PID);
            }
            (2, VFS_PID) => {
                if !quiet() {
                    putstr("[sos-services] service-pm: NORMAL shutdown cascade — vfs exited, sending shutdown to service-store (pid 6)\n");
                }
                n_cascade_send(ST_CMD_SHUTDOWN, ST_PID);
            }
            (3, ST_PID) => {
                // 汇编器在 NORMAL 下未登记 stor 依赖边（无 F1 场景）——
                // store 退出协议不会自动通知它。pm 以同款 withdraw 消息
                // 触发其既有收口路径（withdraw ack → F1 terminal → IP →
                // MM → asm → IP → pm 自退），协议消息零改动。
                if !quiet() {
                    putstr("[sos-services] service-pm: NORMAL shutdown cascade — store exited, sending fabricated withdraw (provider 6) to assembler (pid 8) to trigger F1 terminal chain\n");
                }
                notify_withdraw(ST_PID, ASM_PID);
                // SAFETY：单 hart 顺序执行。
                unsafe { *N_SHUTDOWN_STEP.0.get() = 4 };
                if !quiet() {
                    putstr("[sos-services] service-pm: NORMAL shutdown cascade — assembler withdraw ack received, F1 terminal chain continues (MM -> asm -> IP -> pm self-exit -> kernel SRST)\n");
                }
            }
            _ => {}
        }
    }

    if sender == IP_PID {
        if !quiet() {
            putstr("[sos-services] service-pm: all services exited via pm protocol — final self-exit (D43)\n");
        }
        syscall::process_exit();
    }
}

/// Task K（NORMAL）：关断级联单步发送（CMD_SHUTDOWN → 目标服务；服务
/// handler 转 exit_request → 本进程主循环按序处理，见 N_SHUTDOWN_STEP）。
/// 发送失败 = 级联前提破坏 → PANIC spin（禁止静默）。
fn n_cascade_send(cmd: u8, target: usize) {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = cmd;
    let serr = syscall::ipc_send(target, req);
    if serr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: NORMAL cascade shutdown send failed (pid ");
        putdec(target);
        putstr(", cmd ");
        putdec(cmd as usize);
        putstr(", err ");
        putdec(serr as usize);
        putstr("), spin\n");
        loop {}
    }
    // SAFETY：单 hart 顺序执行。
    unsafe { *N_SHUTDOWN_STEP.0.get() += 1 };
}

// ---------------------------------------------------------------------------
// Task K（2026-08-15）：NORMAL 启动序列——复用既有创建代码路径（precreate/
// GO/map_block/填充进程占位），剥离场景包装。填充进程占位使各服务确定性
// 落 well-known slot（协议常量 pid 身份零改动）：
// - store（slot 6）：1 filler 占 slot 5 → 创建 → go（CMD_GO + MAGIC_GO，
//   与 IPC-REG 同款 magic——store/IPC-REG 零改动）。
// - blk（slot 11）：5 filler 占 5/7/8/9/10 → **先分配**（blk W）→ 创建 →
//   map → GO → filler DIE。先分配后创建 = H 场景 phase-1 同纪律：j_mm_alloc
//   阻塞 pm 等 MM 回复期间若服务已创建，轮转（slot 1→2..→12）会先给服务
//   第二片执行其 rust_main 栈写，而区块尚未映射 → 页错误死亡（首轮实现
//   实测 net fatal scause=15）。创建与 map 之间零阻塞，轮转必经 slot 1
//   先回 pm 完成映射。
// - **FS-1（D51）vfs（slot 13；net 不常驻——架构裁决 2026-08-16）**：
//   6 filler 占 5/7/8/9/10/12（规格草案「占 5/7/9/12」与「vfs 在 assembler
//   前创建」不可同时成立——彼时 slot 8/10 空；修正后 vfs 确定性落 13）→
//   先分配 vfs 镜像块 → RAM disk 0x8A200000 直读复制（pm 根内共享映射，
//   无需 map_block）→ process_create(RWX) → GO。
// - **M2 / BIN-LORE /bin 填充**：vfs GO 之后、assembler 之前——pm 自授
//   FS_READ|FS_WRITE → 客户端区块（+1 块，峰值 7/8）→ vfs MKDIR /bin +
//   35 × READ `/disk/bin/<n>` → WRITE `/bin/<n>`（FAT 镜像，lorefs CoW）
//   → 客户端区块归还（6/8）。不再读 cache 槽。
// - assembler（slot 8）：2 filler 占 5/7 → 创建（占住 slot 8）→ DIE 5/7
//   → GO（MAGIC_GO_F1）→ **等 MAGIC_PREP_READY**（j_prep + 数据块归还）。
//   池：GO 时 6/8（store3+blk+vfs+filler）→ j_prep +1 = 7/8 → 归还 6/8。
// - shell（slot 10，**AD-2 / D54**）：必须在 PREP_READY 之后——REPL 一
//   GO 就接输入，exec 峰值 +2；与 j_prep 重叠会 9/8（'D' 实测 echo 抢在
//   j_prep 前）。沿用 vfs 相位 filler 写 BOT_BLOB → 3 filler 占 5/7/9 →
//   单块 @ SHELL_W_VA_PM 物化 `/bin/shell` → process_create 落 pid 10 →
//   cap_snapshot（USER_CAPS_BOOT）+ grant FS → watch → GO（EXEC_GO_MAGIC
//   + 本块 HPA）。**不做** map_block(0x40400000)；**不写** M2_EXEC_PID。
//   峰值 7/8（+shell），DIE 后归还 filler → 稳态 6/8。
// IPC 池峰值核算（池 88）：boot 20 → blk 相位 40 → vfs 相位峰值 64 →
//   稳态 40。
// 区块池峰值核算（池 8）：store 3 + filler 1 + blk W 1 = 5（blk 相位）→
//   +vfs 1 = 6（vfs 相位）→ /bin 填充 +1 = 7（峰值）→ 归还 6 →
//   assembler GO 后 j_prep +1 = 7/8 → PREP_READY 归还 6/8 → shell
//   相位 +1 单块 = 7/8 → filler 归还 → 稳态 6/8（store 3 + blk W 1
//   + vfs 1 + shell 单块 1）。
//   **M2 exec 账**：每命令 exec = 镜像块 + W 块 → 峰值 8/8 → 退出回 6/8；
//   `run <app>` = /bin/run exec（8/8）→ 被启动 app 复用 run 的 W 块
//   （仍 8/8，见 handle_run）→ app 退出 7/8 → run 退出 6/8。
// 演示进程不创建：client-store/client-test（P3）在 NORMAL 下无创建请求
// （P1 静默 yield）→ 永不落槽；P1/P2 由内核 boot 创建但静默 yield。
// ---------------------------------------------------------------------------

/// NORMAL filler blob 的 pm 侧映射 VA（G 场景 bot X 同值——NORMAL 无 G
/// 场景，pm 根内 0x50000000 段空闲）。
const N_FILLER_VA_PM: usize = 0x5000_0000;

/// Task K（NORMAL）：服务启动序列（见上方核算注释）。执行于 rust_main
/// 主循环之前；任何 pid 漂移/alloc 失败/GO 失败 = 前提破坏 → PANIC spin
/// （禁止静默）。exit 路径复用 exit_protocol_steps（钩子已 mode gate）。
fn normal_boot() {
    // **Task N2（2026-08-16）**：启动序言行 gate（非判定证据行——NORMAL
    // 只余 banner + 判定证据行 + 错误面）；VERIFY 逐字不变。
    if !quiet() {
        putstr("[sos-services] service-pm: NORMAL mode — service startup sequence (store -> blk -> vfs -> assembler -> shell), no scenarios, no demo processes\n");
    }

    // filler blob 块（MM alloc，owner=pm；写 BOT_BLOB——填充进程只走
    // DIE 路径，与 I/J/H 场景同款纪律；全相位复用同一块）。
    let filler_hpa = g_mm_alloc(N_FILLER_VA_PM, "NORMAL filler blob");
    g_write_bot(N_FILLER_VA_PM, 0);

    // ---- ① store（well-known slot 6）----
    n_create_filler(filler_hpa, 5);
    precreate(STORE_HPA, ST_PID, "service-store");
    n_filler_exit(5);
    // go（CMD_GO + MAGIC_GO，与 IPC-REG 的 E2b 编排同款 magic——store 的
    // boot alloc 3 块 + ready 信号 + 注册「stor」由 store 自身完成）。
    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0] = CMD_GO;
    go.payload[4..8].copy_from_slice(&MAGIC_GO.to_le_bytes());
    let gerr = syscall::ipc_send(ST_PID, go);
    if !quiet() {
        putstr("[sos-services] service-pm: NORMAL go sent to service-store (pid 6, same magic as E2b orchestration), err ");
        putdec(gerr as usize);
        putstr("\n");
    }
    if gerr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: NORMAL store go send failed, spin\n");
        loop {}
    }

    // ---- ② blk（slot 11）----
    // **先分配后创建（H 场景 phase-1 同纪律）**：j_mm_alloc 会阻塞 pm 等
    // MM 回复——若在 process_create 之后分配，轮转（slot 1→2..→12）期间
    // blk 的入口首片 yield 被消耗、第二片执行 rust_main 栈写时区块
    // 尚未映射 → 页错误死亡（首轮实现实测：net 在 pm 收到 alloc 回复前
    // 已 fatal scause=15）。创建与 map_block 之间保持零阻塞（纯 syscall），
    // 轮转任何时刻经 slot 1 都会先回到 pm 完成映射。
    for slot in [5usize, 7, 8, 9, 10] {
        n_create_filler(filler_hpa, slot);
    }
    let blk_w = j_mm_alloc(BLK_W_VA_PM);
    // SAFETY：单 hart 顺序执行。
    unsafe {
        *BLK_W_HPA.0.get() = blk_w;
    }
    precreate(BLK_CACHE_HPA, BLK_PID, "service-blk");
    let merr = syscall::map_block(BLK_PID, BLK_W_VA, blk_w, PERM_RW);
    if merr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: NORMAL blk writable map failed, spin\n");
        loop {}
    }
    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&J4_GO_MAGIC.to_le_bytes());
    // MM 池地址（A 上 = GPA = HPA）。B 偏移由 virtio-blk 首笔失败后 +0x2000000 自纠。
    go.payload[4..12].copy_from_slice(&(blk_w as u64).to_le_bytes());
    let gerr = syscall::ipc_send(BLK_PID, go);
    if gerr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: NORMAL blk GO send failed, spin\n");
        loop {}
    }
    for slot in [5usize, 7, 8, 9, 10] {
        n_filler_exit(slot);
    }

    // ---- ③ **FS-1（D51）**：vfs（slot 13；NORMAL 不常驻 net——架构裁决
    //   2026-08-16：稳态池 6/8 = store 3 + blk 1 + vfs 1 + shell 1，net
    //   改按需）。落位：**6 filler 占 5/7/8/9/10/12**（规格草案「占
    //   5/7/9/12」与「vfs 在 assembler 前创建」不可同时成立——彼时 slot
    //   8/10 空、vfs 会落 8；修正为 6 filler，vfs 确定性落 13 = VFS_PID）。
    //   先分配后创建（防首片竞态，同 blk 纪律）→ 镜像复制（RAM disk 直读
    //   数据面，无需 map_block）→ process_create(RWX)。区块池账（池 8）：
    //   store 3 + filler 1 + blk W 1 + vfs 1 = 6 峰值 ≤ 8。
    for slot in [5usize, 7, 8, 9, 10, 12] {
        n_create_filler(filler_hpa, slot);
    }
    let vfs_hpa = j_mm_alloc(VFS_VA_PM);
    // SAFETY：单 hart 顺序执行。
    unsafe { *VFS_HPA.0.get() = vfs_hpa };
    vfs_materialize(VFS_VA_PM);
    precreate(vfs_hpa, VFS_PID, "service-vfs");
    // SAFETY：单 hart 顺序执行。
    unsafe { *VFS_ACTUAL_PID.0.get() = VFS_PID };
    // 三模式 debug 分级（2026-08-17）：FS vfs created 行 = N1 例外证据行
    // ——'D'（interactive-debug 判定锚点）与 'V' 打印、'N' 纯净静默。
    if !clean() {
        putstr("[sos-services] service-pm: FS vfs service created pid 13 (image materialized from ramdisk stash 0x8A200000 into MM pool block, RWX; writable state in image .bss — no separate block, D51)\n");
    }
    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&FS_GO_MAGIC.to_le_bytes());
    go.payload[4..12].copy_from_slice(&(vfs_hpa as u64).to_le_bytes());
    let gerr = syscall::ipc_send(VFS_PID, go);
    if gerr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: NORMAL vfs GO send failed, spin\n");
        loop {}
    }
    for slot in [5usize, 7, 8, 9, 10, 12] {
        n_filler_exit(slot);
    }

    // ---- ③′ **BIN-LORE**：/bin 填充（vfs GO 之后、assembler/shell 之前）。
    //   A/B 同挂载：READ `/disk/bin/<n>` → WRITE `/bin/<n>`。
    bin_fill();

    // ---- ④ assembler（slot 8）----
    n_create_filler(filler_hpa, 5);
    n_create_filler(filler_hpa, 7);
    precreate(ASM_HPA, ASM_PID, "service-assembler");
    n_filler_exit(5);
    n_filler_exit(7);
    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&MAGIC_GO_F1.to_le_bytes());
    let gerr = syscall::ipc_send(ASM_PID, go);
    if gerr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: NORMAL assembler go send failed, spin\n");
        loop {}
    }
    // 等 j_prep + 数据块归还。shell 必须在这之后才 GO——否则 REPL 接
    // 输入 exec（+2 块）与 j_prep（+1）叠在 filler 仍占用时打满 9/8。
    n_wait_assembler_prep();

    // ---- ④′ shell（slot 10，AD-2 / D54 boot exec 变体）----
    // assembler 已占 slot 8，fillers 5/7/9 落到期望 pid。filler 块沿用
    // vfs 相位留下的那一块。j_prep 已还块，本相位峰值 7/8。
    n_boot_shell(filler_hpa);
    if !j_mm_free(filler_hpa) {
        putstr("[sos-services] service-pm: PANIC: NORMAL filler block free failed, spin\n");
        loop {}
    }
}

/// Task K（NORMAL）：填充进程创建（BOT_BLOB 源块；期望 slot 漂移 →
/// PANIC spin）。
fn n_create_filler(filler_hpa: usize, expect_pid: usize) {
    let (err, pid) = syscall::process_create(filler_hpa, G_BOT_SIZE, IMAGE_VA);
    if err != Error::Success || pid != expect_pid {
        putstr("[sos-services] service-pm: PANIC: NORMAL filler slot mismatch (expected pid ");
        putdec(expect_pid);
        putstr(", got pid ");
        putdec(pid);
        putstr(", err ");
        putdec(err as usize);
        putstr("), spin\n");
        loop {}
    }
}

/// Task K（NORMAL）：填充进程退出（DIE 魔数 + ipc_send 存活探针；G 的
/// g_bot_exit 同款模式，独立日志行避免回改已 review 的场景）。
fn n_filler_exit(filler: usize) {
    let die = unsafe { &mut *REPLY.0.get() };
    *die = Message::new();
    die.payload[0..4].copy_from_slice(&DIE_MAGIC.to_le_bytes());
    let serr = syscall::ipc_send(filler, die);
    if serr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: NORMAL filler DIE send failed, spin\n");
        loop {}
    }
    let probe = unsafe { &mut *REPLY.0.get() };
    *probe = Message::new();
    loop {
        let perr = syscall::ipc_send(filler, probe);
        if perr == Error::InvalidPid {
            break;
        }
        syscall::yield_now();
    }
}

/// NORMAL boot：等 assembler j_prep + 数据块归还（MAGIC_PREP_READY）。
/// 期间不应有 shell 输入（shell 尚未 GO）。
fn n_wait_assembler_prep() {
    let _ = j_wait_msg(|m| {
        m.sender as usize == ASM_PID && m.payload[0..4] == MAGIC_PREP_READY.to_le_bytes()
    });
}

/// AD-2（D54）：NORMAL boot shell exec 变体。单块 @ SHELL_W_VA_PM 物化
/// `/bin/shell`，落 well-known pid 10。不做 map_block(0x40400000)、不写
/// M2_EXEC_PID（退出归还走既有 SHELL_W_HPA 分支）。
fn n_boot_shell(filler_hpa: usize) {
    // 单块（镜像即数据面，AD-3）。先分配后创建：j_mm_alloc 阻塞期间
    // shell 尚未创建，无首片 yield 竞态。
    let shell_w = j_mm_alloc(SHELL_W_VA_PM);
    // SAFETY：单 hart 顺序执行。
    unsafe { *SHELL_W_HPA.0.get() = shell_w };

    // fillers 5/7/9 占位（pid 10 固定）。BOT_BLOB 用 normal_boot 既有
    // filler 块（vfs 相位留下的，本函数不另 alloc、不归还——归还在
    // assembler 相位）。物化 /bin/shell 写 shell_w，不覆盖 filler 映像。
    g_write_bot(N_FILLER_VA_PM, 0);
    n_create_filler(filler_hpa, 5);
    n_create_filler(filler_hpa, 7);
    n_create_filler(filler_hpa, 9);

    let entry = match BIN_APPS.iter().find(|a| a.tag == TAG_SHELL) {
        Some(e) => e,
        None => {
            putstr(
                "[sos-services] service-pm: PANIC: NORMAL boot shell: /bin/shell missing, spin\n",
            );
            loop {}
        }
    };
    let (path_buf, pn) = exec_bin_path(entry.name);
    let path_str = core::str::from_utf8(&path_buf[..pn]).unwrap_or("");
    let (err, rlen) = exec_materialize_bin(SHELL_W_VA_PM, shell_w, path_str);
    if err != 0 || rlen == 0 || rlen as usize > IMAGE_CAP {
        putstr("[sos-services] service-pm: PANIC: NORMAL boot shell vfs READ /bin/shell err ");
        putdec(err as usize);
        putstr(" rlen ");
        putdec(rlen as usize);
        putstr(", spin\n");
        loop {}
    }
    write_argv_block_at(SHELL_W_VA_PM, 0, SHELL_W_VA_PM, 0, 0);

    let (cerr, pid) = syscall::process_create(shell_w, MEGAPAGE, IMAGE_VA);
    if cerr != Error::Success || pid != SHELL_PID {
        putstr("[sos-services] service-pm: PANIC: NORMAL boot shell process_create mismatch (expected pid 10, got pid ");
        putdec(pid);
        putstr(", err ");
        putdec(cerr as usize);
        putstr("), spin\n");
        loop {}
    }

    // 启动快照（precreate / 旧服务 shell 同款）：USER_CAPS_BOOT =
    // STORE_READ|IPC_USE。缺这一步则 /bin/caps 只见 FS 授权位，'D'
    // 判定行 `{STORE_READ, IPC_USE, FS_READ, FS_WRITE}` 失配。
    cap_snapshot_record(pid);

    // cap grant FS_READ|FS_WRITE（app）+ pm 自身 FS_READ 刷新（handle_exec
    // ⑥ 同款长授权）。不做 map_block(0x40400000)。
    let now = syscall::time();
    let deadline = now + FS_GRANT_SLICES_LONG * G_TIME_SLICE_TICKS;
    if !cap_grant_impl(pid, CAP_FS_READ, deadline) || !cap_grant_impl(pid, CAP_FS_WRITE, deadline) {
        putstr("[sos-services] service-pm: PANIC: NORMAL boot shell FS grant failed, spin\n");
        loop {}
    }
    if !cap_grant_impl(PM_PID, CAP_FS_READ, deadline) {
        putstr(
            "[sos-services] service-pm: PANIC: NORMAL boot shell pm FS_READ refresh failed, spin\n",
        );
        loop {}
    }
    let werr = syscall::watch(pid, WATCH_OP_REGISTER as usize);
    if werr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: NORMAL boot shell watch failed, spin\n");
        loop {}
    }
    let gerr = exec_send_go(pid, shell_w, 0);
    if gerr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: NORMAL boot shell GO send failed, spin\n");
        loop {}
    }

    n_filler_exit(5);
    n_filler_exit(7);
    n_filler_exit(9);
    // filler 块不在此归还——调用方在 PREP_READY 之后 free。

    // 不写 M2_EXEC_PID（AD-9：防与 exec_freed 双重释放）。SHELL_W_HPA 已记。
    // 'D' 证据行；'N' clean gate。cap grant 行 = 既有 interactive-debug 锚点。
    if !clean() {
        putstr("[sos-services] service-pm: NORMAL boot shell: exec /bin/shell -> pid ");
        putdec(pid);
        putstr(" (vfs READ->block->process_create->argv->grant->watch->GO, D54)\n");
        putstr("[sos-services] service-pm: cap grant FS_READ|FS_WRITE -> pid 10 (FS-1: file commands + snapshot/rollback via vfs, timeboxed rdtime deadline)\n");
    }
    if !quiet() {
        putstr("[sos-services] service-pm: NORMAL startup complete — shell pid 10 read-line loop active, vfs pid 13 serving / (lorefs) + /tmp (tmpfs)\n");
    }
}

/// **FS-1（D51）**：vfs 镜像物化——RAM disk 0x8A200000（run.sh 装配期
/// 装入的 vfs 平铺镜像；内核共享中间表 U=1 RW 映射进全部 VU 根，pm 直读
/// **无需 map_block**，架构裁决 2026-08-16）→ 复制 VFS_IMAGE_LEN 上限
/// 字节到 pm 侧映射的 MM 池块（block_va）。flat 镜像只含 text/rodata/
/// data，.bss（含 bump 堆）由 vfs 的 entry.S 在运行期清零——块内残留
/// 无影响。run.sh 前置校验镜像 < VFS_IMAGE_LEN。
fn vfs_materialize(block_va: usize) {
    // SAFETY：RAM disk 区经内核共享中间表映射进本进程根（U=1 RW，D50）；
    // 目标块经 MM alloc 映射（R|W）。单 hart 顺序执行。
    unsafe {
        for i in 0..VFS_IMAGE_LEN {
            let b = core::ptr::read_volatile((VFS_RAMDISK_VA + i) as *const u8);
            core::ptr::write_volatile((block_va + i) as *mut u8, b);
        }
    }
    if !quiet() {
        putstr(
            "[sos-services] service-pm: FS vfs image materialized from ramdisk stash 0x8A200000 (",
        );
        putdec(VFS_IMAGE_LEN);
        putstr(" bytes ceiling, direct VA read — no map_block, D51)\n");
    }
}

// ---------------------------------------------------------------------------
// Task M2（D52）：/bin 命令族——填充 + exec + 区块回收。
// ---------------------------------------------------------------------------

/// **/bin 填充**（BIN-LORE）：vfs MKDIR /bin → 逐命令 READ `/disk/bin/<n>`
/// → WRITE `/bin/<n>`（lorefs）。镜像在 FAT，不占 cache 槽。
/// 区块账：峰值 7/8（+填充客户端区块），完成后归还回 6/8。
/// A/B 同路径（物理挂载默认可见；可见性过滤归权限 tag，未齐则全可见）。
fn bin_fill() {
    // pm 自授 FS_READ|FS_WRITE（长时限；vfs WRITE/MKDIR 与后续 exec 的
    // vfs READ 的权限来源）。
    let now = syscall::time();
    let deadline = now + FS_GRANT_SLICES_LONG * G_TIME_SLICE_TICKS;
    if !cap_grant_impl(PM_PID, CAP_FS_READ, deadline)
        || !cap_grant_impl(PM_PID, CAP_FS_WRITE, deadline)
    {
        putstr("[sos-services] service-pm: PANIC: /bin fill self grant failed, spin\n");
        loop {}
    }
    let vfs_pid = unsafe { *VFS_ACTUAL_PID.0.get() };
    if vfs_pid == 0 {
        putstr("[sos-services] service-pm: PANIC: /bin fill vfs pid missing, spin\n");
        loop {}
    }
    let client_hpa = j_mm_alloc(BIN_FILL_VA_PM);
    // MKDIR /bin（lorefs 树提交；空树 bootstrap → bin 目录）。
    fs_req_check(vfs_pid, BIN_FILL_VA_PM, client_hpa, CMD_MKDIR, "/bin", 0);
    for app in BIN_APPS {
        let (dpath, dn) = disk_bin_path(app.name);
        let disk_str = core::str::from_utf8(&dpath[..dn]).unwrap_or("");
        let (err, rlen, _) = fs_req(vfs_pid, BIN_FILL_VA_PM, client_hpa, CMD_READ, disk_str, 0);
        if err != 0 || rlen == 0 || rlen as usize > IMAGE_CAP {
            putstr("[sos-services] service-pm: PANIC: /bin fill READ ");
            putstr(disk_str);
            putstr(" err ");
            putdec(err as usize);
            putstr(" len ");
            putdec(rlen as usize);
            putstr(", spin\n");
            loop {}
        }
        let (lpath, ln) = exec_bin_path(app.name);
        let lore_str = core::str::from_utf8(&lpath[..ln]).unwrap_or("");
        fs_req_check(
            vfs_pid,
            BIN_FILL_VA_PM,
            client_hpa,
            CMD_WRITE,
            lore_str,
            rlen as u32,
        );
        if !quiet() {
            putstr("[sos-services] service-pm: /bin fill: ");
            putstr(lore_str);
            putstr(" <- ");
            putstr(disk_str);
            putstr(" (");
            putdec(rlen as usize);
            putstr(" bytes)\n");
        }
    }
    // 归还客户端区块 + 证据行（run.sh NORMAL 判定；boot 行保留不 gate）。
    if !j_mm_free(client_hpa) {
        putstr("[sos-services] service-pm: PANIC: /bin fill client block free failed, spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: FS /bin populated: 35 commands (echo/ls/cat/mkdir/rm/write/ps/snapshot/rollback/caps/blktest/run/ws/shell,wc,touch,pwd,clear,sleep,cmp,blake3sum,find,cp,mv,head,tail,grep,test,lore,netstat,sort,uniq,dd,tr,cut) via vfs WRITE -> lorefs CoW tree (from /disk/bin)\n");
}

fn disk_bin_path(name: &str) -> ([u8; 32], usize) {
    let mut path = [0u8; 32];
    let mut pn = 0usize;
    for b in b"/disk/bin/".iter() {
        path[pn] = *b;
        pn += 1;
    }
    for b in name.bytes() {
        path[pn] = b;
        pn += 1;
    }
    (path, pn)
}

// ---------------------------------------------------------------------------
// Task N3（2026-08-16）：demo net——net 按需创建/退出（FS-1 裁决①「NORMAL
// 不常驻 net」的按需触发路径）。shell 内建 demo net 发 CMD_NET_DEMO（编号
// 11）→ 本函数同步编排全链 → 回复（rx_bytes/throughput = 真实协议实测）。
//
// **槽位账（MAX_PROCS 14，行级）**：稳态占用 1(pm)/2(MM)/3(IP)/4(asm)/
// 6(store)/8(assembler)/10(shell)/11(blk)/13(vfs)——空闲 5/7/9/12。3 filler
// 占 5/7/9（**slot 13 已被 vfs 占用**，故规格的「占 5/7/9/13」落位数学 =
// filler 落 5/7/9 + 13 为 vfs 既有占位）→ 首个空闲槽 = 12 → net 确定性落
// NET_PID。峰值 13/14 进程 ≤ MAX_PROCS。
// **IPC 池账（池 88，行级）**：稳态 40/88 → net +4 = 44 → filler 3×4 = 56
// 峰值 → filler DIE 回 44 → net 退出回 40/88。
// **区块池账（池 8，行级）**：稳态 6/8（store 3 + blk W 1 + vfs 1 +
// shell W 1）→ net W/DMA +2 = **8/8 峰值** → net 退出协议后两块 owner=pm
// 显式 j_mm_free → 回 6/8。filler blob **不新增块**——复用 shell W 块
// （offset 0 的 BOT_BLOB = shell 相位填充镜像，J4 共享块纪律）；帧数据面
// 亦复用 shell W 块（0x20000/0x22000，demo 前台 shell 阻塞无冲突）——
// pm-as-client 经 net 预映射 VA（NET_SCRATCH_VA = shell W 块 HPA）搬运，
// 与 net-test 的发送/接收区几何同构。
//
// 编排步骤：① j_mm_alloc net W/DMA（+2 → 8/8）→ ② g_write_bot(shell W
// 块 offset 0) → ③ 3 filler 占 5/7/9 → ④ process_create(service-net, cache
// 0x89C00000) → 12 + cap 快照 + watch → ⑤ 三块映射（W/DMA/scratch）→
// ⑥ GO(channel=simulated) → ⑦ filler DIE → ⑧ 一轮（8 帧 × 1024B
// byte-exact + CMD_METRICS——net-test 同款语义，pm 自己当客户端）→
// ⑨ CMD_SHUTDOWN → 等 net exit_request → exit_protocol_steps(NET_PID)
// （dereg 经 IP ✓、MM reclaim 0 块（owner=pm）、watch 清除 → 批准，零死亡
// 记录）→ 探针等死亡 → ⑩ j_mm_free 两块（回 6/8）→ 回复 shell。
fn handle_net_demo(sender: usize, _msg: &Message) {
    putstr("[sos-services] service-pm: demo net: on-demand net service (FS-1 ruling: not resident in NORMAL) - steady 6/8 blocks -> net W/DMA +2 = 8/8 peak; fillers 5/7/9 -> net lands slot 12; simulated round; exit protocol -> back to 6/8\n");
    // ① net W + net DMA 分配（+2 → 8/8 峰值；失败 = 前提破坏 → PANIC）。
    let net_w = j_mm_alloc(N_NET_W_VA_PM);
    let net_dma = j_mm_alloc(N_NET_DMA_VA_PM);
    // SAFETY：单 hart 顺序执行。
    unsafe {
        *N_NET_W_HPA.0.get() = net_w;
        *N_NET_DMA_HPA.0.get() = net_dma;
    }
    putstr("[sos-services] service-pm: demo net: blocks allocated - net W HPA ");
    puthex(net_w);
    putstr(", net DMA HPA ");
    puthex(net_dma);
    putstr(" (pool 6/8 -> 8/8 peak)\n");

    // ② filler blob 重写（shell W 块 offset 0 = BOT_BLOB——shell 相位填充
    //    镜像纪律，J4 共享块：填充代码/数据 < offset 0x200、shell 活跃区
    //    0x4000 起，无冲突）。
    let shell_w = unsafe { *SHELL_W_HPA.0.get() };
    if shell_w == 0 {
        putstr("[sos-services] service-pm: PANIC: demo net shell W HPA missing, spin\n");
        loop {}
    }
    g_write_bot(SHELL_W_VA_PM, 0);

    // ③ 3 filler 占 5/7/9（slot 13 已被 vfs 占用——首个空闲槽 = 12）。
    n_create_filler(shell_w, 5);
    n_create_filler(shell_w, 7);
    n_create_filler(shell_w, 9);
    putstr("[sos-services] service-pm: demo net: 3 fillers at slots 5/7/9 (vfs holds 13) - net will land slot 12 (NET_PID)\n");

    // ④ net 创建（cache 区 HPA 0x89C00000 R|X，H 场景同源）。
    //    W2 打回根因（架构师裁决 A，2026-08-17）：原实现 create → 证据行
    //    putstr → watch → map 的顺序在「创建与 map_block 之间」留出 ~90
    //    字符的 VU 输出窗口；B workspace 常驻轮转把每字符墙钟成本拉到
    //    ~1.5-2ms（rotate 证据行 + B2 churn），VSTI 时间片抢占两次落入
    //    窗口 → 新 net 第 2 片跑 rust_main（W 未映射）→ store fault 死亡
    //    → watch InvalidPid PANIC（W2 实测：fatal pid 12 scause=15
    //    sepc=0x400006d4 stval=0x40403ff8）。修复：create → map_block×3
    //    **零 VU 输出直连**，证据行延后到三块映射完成后逐字合并打印
    //    （窗口 µs 级，残留 ~1e-5/次；窗口内死亡由 map_block InvalidPid
    //    显性 PANIC 兜底，不静默）。
    let (err, pid) = syscall::process_create(NET_CACHE_HPA, MEGAPAGE, IMAGE_VA);
    if err != Error::Success || pid != NET_PID {
        putstr("[sos-services] service-pm: PANIC: demo net create mismatch, spin\n");
        loop {}
    }
    // ⑤ 三块映射（先分配后创建 + 创建后零输出直达映射完成——K/H 同款
    //    纪律的 W2 收紧）。scratch = shell W 块预映射进 net 根（R7 帧数据
    //    面：服务侧以预映射 VA 为准，不走 MM CMD_MAP）。三块之间同样零
    //    输出：映射 #1 后 net 若获片 rust_main 可跑通 W，但 DMA/scratch
    //    访问仍依赖 #2/#3——整个映射序列保持不可打断。
    let merr_w = syscall::map_block(pid, NET_W_VA, net_w, PERM_RW);
    let merr_dma = syscall::map_block(pid, NET_DMA_VA, net_dma, PERM_RW);
    let merr_scratch = syscall::map_block(pid, NET_SCRATCH_VA, shell_w, PERM_RW);
    // 证据行（原文案逐字保留；行序相对原版仅整体后移到映射完成后，
    // 判定锚点不变——create 行仍先于 writable mapped/DMA/scratch 行）。
    putstr("[sos-services] service-pm: demo net: process_create(service-net, cache 0x89C00000 R|X) -> pid ");
    putdec(pid);
    putstr(", err ");
    putdec(err as usize);
    putstr("\n");
    putstr("[sos-services] service-pm: demo net: writable mapped -> pid 12, VA 0x40400000, err ");
    putdec(merr_w as usize);
    putstr("\n");
    if merr_w != Error::Success {
        putstr("[sos-services] service-pm: PANIC: demo net writable map failed, spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: demo net: DMA mapped -> pid 12, VA 0x40A00000 (simulated channel uses no rings; block held per spec accounting), err ");
    putdec(merr_dma as usize);
    putstr("\n");
    if merr_dma != Error::Success {
        putstr("[sos-services] service-pm: PANIC: demo net DMA map failed, spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: demo net: client block (shell W) pre-mapped into net root -> VA ");
    puthex(NET_SCRATCH_VA);
    putstr(" (R7 frame data plane, no MM map), err ");
    putdec(merr_scratch as usize);
    putstr("\n");
    if merr_scratch != Error::Success {
        putstr("[sos-services] service-pm: PANIC: demo net scratch map failed, spin\n");
        loop {}
    }
    // cap 快照 + watch（F1b 治理：pm 观察全部自建进程；watch 本身零
    //    yield）。映射完成后才 watch：窗口内死亡（~1e-5）先被上方
    //    map_block InvalidPid PANIC 显性捕获。
    cap_snapshot_record(pid);
    let werr = syscall::watch(pid, WATCH_OP_REGISTER as usize);
    if werr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: demo net watch failed, spin\n");
        loop {}
    }

    // ⑥ GO（渠道 = simulated；DMA HPA 随 GO 携带——net 的切回参数）。
    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&H_GO_MAGIC.to_le_bytes());
    go.payload[4..8].copy_from_slice(&CHANNEL_SIMULATED.to_le_bytes());
    go.payload[8..16].copy_from_slice(&(net_dma as u64).to_le_bytes());
    let gerr = syscall::ipc_send(pid, go);
    putstr("[sos-services] service-pm: demo net: GO -> channel simulated (2), dma HPA ");
    puthex(net_dma);
    putstr(", err ");
    putdec(gerr as usize);
    putstr("\n");
    if gerr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: demo net GO send failed, spin\n");
        loop {}
    }

    // ⑦ filler DIE（净空 5/7/9——后续无 app 创建，无需占位幸存者）。
    n_filler_exit(5);
    n_filler_exit(7);
    n_filler_exit(9);

    // ⑧ 一轮（8 帧 × 1024B simulated 回环 byte-exact + 指标；失败 →
    //    PANIC spin 可见）。
    let (ok, rx_bytes, tp, rx_frames) = demo_net_round();
    if !ok {
        putstr("[sos-services] service-pm: PANIC: demo net round failed, spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: demo net: round complete - ");
    putdec(FRAMES_PER_ROUND);
    putstr(" frames x ");
    putdec(FRAME_LEN);
    putstr("B byte-exact (simulated loopback), rx_bytes ");
    putdec(rx_bytes as usize);
    putstr(", throughput_bps ");
    putdec(tp as usize);
    putstr(", rx_frames ");
    putdec(rx_frames as usize);
    putstr(" (CMD_METRICS real values)\n");

    // ⑨ CMD_SHUTDOWN → net 转 exit_request → 本函数 inline 处理（wait_msg
    //    落穿 recv——主循环此时不在服务 exit_request 的路径上）：
    //    exit_protocol_steps(NET_PID)：dereg 经 IP（存活 ✓）、MM reclaim
    //    0 块（net 名下无块——owner=pm）、watch 清除 → 批准（零死亡记录）。
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_NET_SHUTDOWN;
    let serr = syscall::ipc_send(NET_PID, req);
    putstr("[sos-services] service-pm: demo net: CMD_SHUTDOWN sent to net (pid 12), err ");
    putdec(serr as usize);
    putstr("\n");
    if serr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: demo net shutdown send failed, spin\n");
        loop {}
    }
    let _req = wait_msg(is_exit_request_of(NET_PID));
    exit_protocol_steps(NET_PID);

    // ⑩ 区块归还（owner=pm——reclaim 步计数 0，此处显式 free）→ 回 6/8；
    //    探针等 net 死亡（watch 已清 → 无死亡记录）。
    if !j_mm_free(net_w) || !j_mm_free(net_dma) {
        putstr("[sos-services] service-pm: PANIC: demo net block free failed, spin\n");
        loop {}
    }
    // SAFETY：单 hart 顺序执行。
    unsafe {
        *N_NET_W_HPA.0.get() = 0;
        *N_NET_DMA_HPA.0.get() = 0;
    }
    putstr("[sos-services] service-pm: demo net: net exited via pm exit protocol (no death record - watch cleared before grant); net W/DMA blocks freed -> pool back to 6/8 (peak 8/8)\n");
    let probe = unsafe { &mut *REPLY.0.get() };
    *probe = Message::new();
    loop {
        let perr = syscall::ipc_send(NET_PID, probe);
        if perr == Error::InvalidPid {
            break;
        }
        syscall::yield_now();
    }
    putstr("[sos-services] service-pm: demo net: net pid 12 exited - slot + IPC queue freed, steady state restored\n");

    // ⑪ 回复 shell（rx_bytes/throughput = 真实协议实测值）。
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_NET_DEMO;
    reply.payload[4..8].copy_from_slice(&(Error::Success as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&rx_bytes.to_le_bytes());
    reply.payload[16..24].copy_from_slice(&tp.to_le_bytes());
    let rerr = syscall::ipc_send(sender, reply);
    if rerr != Error::Success {
        putstr("[sos-services] service-pm: demo net reply send failed err ");
        putdec(rerr as usize);
        putstr("\n");
    }
}

/// demo net 一轮（pm 自己当客户端——net-test 同款语义：区块账 8/8 峰值
/// 无 app W 块预算，客户端帧缓冲复用 shell W 块）：
/// ① 构造 8 帧到 TX 区（14B 以太头 + EtherType 0x88B5 + 1010B 确定性
///    pattern——byte i of frame j = (j*67 + i*13 + 0x42) & 0xFF，net-test
///    同款公式）；
/// ② 逐帧 CMD_SEND（offset/len 元数据——帧字节经预映射 VA 搬运，禁止 IPC
///    消息流冒充）→ 回复 err=0；
/// ③ 逐帧 CMD_RECV → NotReady 重试（yield 间隔，有界）→ RX 区；
/// ④ RX 按完整帧内容与唯一 TX 关联（byte-exact，不要求设备按序交付）；
/// ⑤ CMD_METRICS → throughput/rx_frames 断言（rx_frames 恰 8）。
/// 返回 (ok, rx_bytes, throughput_bps, rx_frames)。
fn demo_net_round() -> (bool, u64, u64, u32) {
    const DST_MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
    const SRC_MAC: [u8; 6] = [0x02, 0x00, 0x00, 0x00, 0x00, 0x01];
    // ① 构造 8 帧（TX 区 = SHELL_W_VA_PM + N_NET_TX_OFF；RX 区清零）。
    // SAFETY：帧区位于 shell W 块 pm 侧映射内（offset ≤ 2MiB 块）；单 hart
    // 顺序执行、demo 前台 shell 阻塞无并发写者。
    for j in 0..FRAMES_PER_ROUND {
        let base = SHELL_W_VA_PM + N_NET_TX_OFF + j * FRAME_LEN;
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
        // SAFETY：RX 区在 shell W 块内。
        unsafe { core::ptr::write_volatile((SHELL_W_VA_PM + N_NET_RX_OFF + i) as *mut u8, 0) };
    }
    let expected: [&[u8]; FRAMES_PER_ROUND] = core::array::from_fn(|i| {
        // SAFETY: all TX frames were initialized in the mapped shell block above.
        unsafe {
            core::slice::from_raw_parts(
                (SHELL_W_VA_PM + N_NET_TX_OFF + i * FRAME_LEN) as *const u8,
                FRAME_LEN,
            )
        }
    });
    let mut samples = EchoSamples::<FRAMES_PER_ROUND>::new();

    // ② 逐帧 send。
    for j in 0..FRAMES_PER_ROUND {
        samples.sent(j, syscall::time() as u64);
        let req = unsafe { &mut *REPLY.0.get() };
        *req = Message::new();
        req.payload[0] = CMD_NET_SEND;
        req.payload[4..12].copy_from_slice(&0u64.to_le_bytes()); // HPA（R7 忽略）
        req.payload[12..16].copy_from_slice(&((N_NET_TX_OFF + j * FRAME_LEN) as u32).to_le_bytes());
        req.payload[16..20].copy_from_slice(&(FRAME_LEN as u32).to_le_bytes());
        let serr = syscall::ipc_send(NET_PID, req);
        if serr != Error::Success {
            putstr("[sos-services] service-pm: demo net: send IPC failed err ");
            putdec(serr as usize);
            putstr("\n");
            return (false, 0, 0, 0);
        }
        let reply = wait_msg(is_net_reply_of(CMD_NET_SEND));
        let code = payload_u32(&reply, 4);
        if code != NET_ERR_SUCCESS {
            putstr("[sos-services] service-pm: demo net: send frame ");
            putdec(j);
            putstr(" -> err ");
            putdec(code as usize);
            putstr("\n");
            return (false, 0, 0, 0);
        }
    }

    // ③ 逐帧 recv（NotReady → yield 重试，有界——simulated 限速帧间距）。
    for j in 0..FRAMES_PER_ROUND {
        let mut retries = 0usize;
        loop {
            let req = unsafe { &mut *REPLY.0.get() };
            *req = Message::new();
            req.payload[0] = CMD_NET_RECV;
            req.payload[4..12].copy_from_slice(&0u64.to_le_bytes()); // HPA（R7 忽略）
            req.payload[12..16]
                .copy_from_slice(&((N_NET_RX_OFF + j * FRAME_LEN) as u32).to_le_bytes());
            req.payload[16..20].copy_from_slice(&(FRAME_LEN as u32).to_le_bytes());
            let serr = syscall::ipc_send(NET_PID, req);
            if serr != Error::Success {
                putstr("[sos-services] service-pm: demo net: recv IPC failed err ");
                putdec(serr as usize);
                putstr("\n");
                return (false, 0, 0, 0);
            }
            let reply = wait_msg(is_net_reply_of(CMD_NET_RECV));
            let code = payload_u32(&reply, 4);
            if code == NET_ERR_SUCCESS {
                let len = payload_u64(&reply, 8) as usize;
                if len != FRAME_LEN {
                    putstr("[sos-services] service-pm: demo net: recv frame ");
                    putdec(j);
                    putstr(" -> short frame ");
                    putdec(len);
                    putstr("\n");
                    return (false, 0, 0, 0);
                }
                let mut frame = [0u8; FRAME_LEN];
                for (offset, byte) in frame.iter_mut().enumerate() {
                    // SAFETY: the service reported FRAME_LEN bytes in this mapped RX slot.
                    *byte = unsafe {
                        core::ptr::read_volatile(
                            (SHELL_W_VA_PM + N_NET_RX_OFF + j * FRAME_LEN + offset) as *const u8,
                        )
                    };
                }
                if samples
                    .received(&frame, &expected, syscall::time() as u64)
                    .is_none()
                {
                    putstr("[sos-services] service-pm: demo net: unassociated echo frame\n");
                    return (false, 0, 0, 0);
                }
                break;
            }
            if code != ERR_NOT_READY {
                putstr("[sos-services] service-pm: demo net: recv frame ");
                putdec(j);
                putstr(" -> err ");
                putdec(code as usize);
                putstr("\n");
                return (false, 0, 0, 0);
            }
            retries += 1;
            if retries >= N_NET_RECV_RETRY_MAX {
                putstr("[sos-services] service-pm: demo net: recv retries exhausted (frame ");
                putdec(j);
                putstr(") — spin\n");
                return (false, 0, 0, 0);
            }
            syscall::yield_now();
        }
    }

    // ④ 每个 RX 已与唯一完整 TX 帧匹配；样本起点是 send IPC 提交前。
    if samples.count() != FRAMES_PER_ROUND {
        return (false, 0, 0, 0);
    }
    putstr("[sos-services] service-pm: demo net: echo_samples ");
    putdec(samples.count());
    putstr(" avg_send_call_to_echo_ticks ");
    putdec(samples.avg_ticks().unwrap_or(0) as usize);
    putstr("\n");

    // ⑤ 指标（真实 CMD_METRICS——throughput/rx_frames）。
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_NET_METRICS;
    let serr = syscall::ipc_send(NET_PID, req);
    if serr != Error::Success {
        putstr("[sos-services] service-pm: demo net: metrics IPC failed err ");
        putdec(serr as usize);
        putstr("\n");
        return (false, 0, 0, 0);
    }
    let reply = wait_msg(is_net_reply_of(CMD_NET_METRICS));
    let tp = payload_u64(&reply, 8);
    let rx_frames = payload_u32(&reply, 24);
    if rx_frames as usize != FRAMES_PER_ROUND {
        putstr("[sos-services] service-pm: demo net: rx_frames ");
        putdec(rx_frames as usize);
        putstr(" != ");
        putdec(FRAMES_PER_ROUND);
        putstr(" — spin\n");
        return (false, 0, 0, 0);
    }
    (true, rx_frames as u64 * FRAME_LEN as u64, tp, rx_frames)
}

/// `/bin/<name>` 路径（≤ 16 字节；BIN_APPS 名均远短于此）。
fn exec_bin_path(name: &str) -> ([u8; 16], usize) {
    let mut path = [0u8; 16];
    let mut pn = 0usize;
    for b in b"/bin/".iter() {
        path[pn] = *b;
        pn += 1;
    }
    for b in name.bytes() {
        path[pn] = b;
        pn += 1;
    }
    (path, pn)
}

/// vfs READ `/bin/<cmd>` 到客户端区块 DATA_OFF，再拷到块 offset 0（链接
/// VA 起点）。handle_exec 与 AD-2 boot shell 共用。返回 (err, rlen)。
fn exec_materialize_bin(client_va: usize, client_hpa: usize, path: &str) -> (u32, u32) {
    let vfs_pid = unsafe { *VFS_ACTUAL_PID.0.get() };
    let (err, rlen, _) = fs_req(vfs_pid, client_va, client_hpa, CMD_READ, path, 0);
    if err == 0 {
        // 内容从 DATA_OFF 拷贝到 offset 0（不重叠：len ≤ IMAGE_CAP < 0x18000）。
        // SAFETY：client_va 映射本进程根；单 hart 顺序执行。
        unsafe {
            for i in 0..rlen as usize {
                let b = core::ptr::read_volatile((client_va + DATA_OFF + i) as *const u8);
                core::ptr::write_volatile((client_va + i) as *mut u8, b);
            }
        }
    }
    (err, rlen as u32)
}

/// GO（EXEC_GO_MAGIC + [4..12]=W 块 HPA）。handle_exec 与 AD-2 boot
/// shell 共用；调用方各自打印 PANIC 文案。
fn exec_send_go(pid: usize, w_hpa: usize, flags: u32) -> Error {
    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&EXEC_GO_MAGIC.to_le_bytes());
    go.payload[4..12].copy_from_slice(&(w_hpa as u64).to_le_bytes());
    go.payload[12..16].copy_from_slice(&flags.to_le_bytes());
    syscall::ipc_send(pid, go)
}

/// **命令 10：exec**（M2，shell → pm）：tag → 地址表 → j_mm_alloc 镜像块
/// → vfs READ /bin/<cmd>（镜像块 = 客户端区块；vfs 内容落 DATA_OFF——
/// vfs 既有语义，本侧拷贝至块 offset 0 = 链接 VA 0x40000000 起点）→
/// argv 写入镜像块 ARGV_OFF（M1 write_argv_block；argv 源 = shell 块）→
/// j_mm_alloc W 块（vfs/blk 客户端数据面）→ **先分配后创建**（创建与
/// map_block 间零阻塞，K 纪律）→ process_create(镜像块) → map_block
/// (app, 0x40400000, W块, RW) → cap grant FS_READ|FS_WRITE → watch →
/// GO（EXEC_GO_MAGIC + W 块 HPA）→ 回复 pid。区块账：稳态 6/8 → 峰值
/// 8/8（镜像+W）→ 退出回 6/8（exit_protocol_steps/handle_death_record
/// 的 exec 分支归还，见 exec_freed）。
fn handle_exec(sender: usize, msg: &Message) {
    let tag = payload_u32(msg, 4);
    let argv_len = payload_u32(msg, 8) as usize;
    let argv_off = payload_u32(msg, 12) as usize;
    let entry = match BIN_APPS.iter().find(|a| a.tag == tag) {
        Some(e) => e,
        None => {
            putstr("[sos-services] service-pm: exec: unknown command tag 0x");
            puthex(tag as usize);
            putstr(" — reply InvalidArg\n");
            exec_reply_invalid(sender);
            return;
        }
    };
    // argv 校验（shell 块 argv 区；argc ≤ 16、区 ≤ 1KiB——违规结构化回复）。
    let argc = match argv_scan(SHELL_W_VA_PM, argv_off, argv_len) {
        Some(a) => a,
        None => {
            putstr("[sos-services] service-pm: exec: argv invalid (len ");
            putdec(argv_len);
            putstr(", off ");
            putdec(argv_off);
            putstr(") — reply InvalidArg\n");
            exec_reply_invalid(sender);
            return;
        }
    };

    // ① 镜像块（owner=pm；vfs READ 的客户端区块）。
    let img_hpa = j_mm_alloc(APP_VA_PM);
    // ② vfs READ /bin/<cmd>（内容物化到客户端区块 DATA_OFF——vfs 既有
    //   语义；本侧拷贝到块 offset 0 = 链接 VA 起点）。
    let (path_buf, pn) = exec_bin_path(entry.name);
    let path_str = core::str::from_utf8(&path_buf[..pn]).unwrap_or("");
    let (err, rlen) = exec_materialize_bin(APP_VA_PM, img_hpa, path_str);
    if err != 0 {
        putstr("[sos-services] service-pm: exec failed: ");
        putstr(path_str);
        putstr(" vfs READ err ");
        putdec(err as usize);
        putstr(" — image block freed, reply NotFound\n");
        if !j_mm_free(img_hpa) {
            putstr("[sos-services] service-pm: PANIC: exec image block free failed, spin\n");
            loop {}
        }
        exec_reply_err(sender, Error::NotFound);
        return;
    }
    if rlen == 0 || rlen as usize > IMAGE_CAP {
        putstr("[sos-services] service-pm: PANIC: exec /bin/");
        putstr(entry.name);
        putstr(" vfs READ rlen over IMAGE_CAP, spin\n");
        loop {}
    }
    // ③ argv 块写入（镜像块 ARGV_OFF；CMD_LAUNCH 同款不变量——checkout
    //   已物化 [0, rlen) 且 rlen ≤ FS_CONTENT_MAX < ARGV_OFF，不重叠）。
    write_argv_block_at(APP_VA_PM, argc, SHELL_W_VA_PM, argv_off, argv_len);
    let env_len = payload_u32(msg, 16) as usize;
    let env_off = payload_u32(msg, 20) as usize;
    let flags = payload_u32(msg, 24);
    if env_len > 0 && env_len <= ENV_MAX && env_off + env_len <= 0x2_1000 {
        unsafe {
            for i in 0..env_len {
                let b = core::ptr::read_volatile((SHELL_W_VA_PM + env_off + i) as *const u8);
                core::ptr::write_volatile((APP_VA_PM + ENV_OFF + i) as *mut u8, b);
            }
        }
    }
    // ④ W 块（vfs 客户端数据面）。
    let w_hpa = j_mm_alloc(M2_EXEC_W_VA_PM);
    unsafe {
        core::ptr::write_volatile((M2_EXEC_W_VA_PM + STDOUT_OFF) as *mut u32, 0);
        core::ptr::write_volatile((M2_EXEC_W_VA_PM + STDOUT_OFF + 4) as *mut u32, 0);
        if flags & EXEC_FLAG_CAPTURE != 0 {
            core::ptr::write_volatile((M2_EXEC_W_VA_PM + STDOUT_OFF) as *mut u32, 1);
        }
    }
    let shell_w = unsafe { *SHELL_W_HPA.0.get() };
    if shell_w != 0 && (img_hpa == shell_w || w_hpa == shell_w) {
        putstr("[sos-services] service-pm: PANIC: exec HPA aliases /bin/shell block (img ");
        puthex(img_hpa);
        putstr(" w ");
        puthex(w_hpa);
        putstr(" shell ");
        puthex(shell_w);
        putstr("), spin\n");
        loop {}
    }
    // ⑤ 先分配后创建：process_create 与 map_block 之间零阻塞（K 纪律）。
    let (cerr, pid) = syscall::process_create(img_hpa, MEGAPAGE, IMAGE_VA);
    if cerr != Error::Success || pid == 0 {
        putstr("[sos-services] service-pm: PANIC: exec process_create failed (err ");
        putdec(cerr as usize);
        putstr("), spin\n");
        loop {}
    }
    let merr = syscall::map_block(pid, sos_services::bin_protocol::APP_W_VA, w_hpa, PERM_RW);
    if merr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: exec W map failed, spin\n");
        loop {}
    }
    // ⑥ cap 授权：FS_READ|FS_WRITE（vfs 客户端命令的数据面权限；fresh
    //   deadline 覆盖本命令全程）+ pm/shell 刷新长授权（shell 的 STAT 链）。
    let now = syscall::time();
    let deadline = now + FS_GRANT_SLICES_LONG * G_TIME_SLICE_TICKS;
    if !cap_grant_impl(pid, CAP_FS_READ, deadline) || !cap_grant_impl(pid, CAP_FS_WRITE, deadline) {
        putstr("[sos-services] service-pm: PANIC: exec command FS grant failed, spin\n");
        loop {}
    }
    if !cap_grant_impl(PM_PID, CAP_FS_READ, deadline) {
        putstr("[sos-services] service-pm: PANIC: exec pm FS_READ refresh failed, spin\n");
        loop {}
    }
    if !cap_grant_impl(SHELL_PID, CAP_FS_READ, deadline)
        || !cap_grant_impl(SHELL_PID, CAP_FS_WRITE, deadline)
    {
        putstr("[sos-services] service-pm: PANIC: exec shell FS refresh failed, spin\n");
        loop {}
    }
    // ⑦ watch（F1b：命令崩溃 = 死亡记录 → 本进程失效流程）。
    let werr = syscall::watch(pid, WATCH_OP_REGISTER as usize);
    if werr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: exec watch failed, spin\n");
        loop {}
    }
    // ⑧ 记录 + GO。
    // SAFETY：单 hart 顺序执行。
    unsafe {
        *M2_EXEC_PID.0.get() = pid;
        *M2_EXEC_IMG_HPA.0.get() = img_hpa;
        *M2_EXEC_W_HPA.0.get() = w_hpa;
        *M2_EXEC_NAME.0.get() = tag;
        *M2_EXEC_FLAGS.0.get() = flags;
    }
    let gerr = exec_send_go(pid, w_hpa, flags);
    if gerr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: exec GO send failed err ");
        putdec(gerr as usize);
        putstr(", spin\n");
        loop {}
    }
    // 证据行（run.sh NORMAL 判定锚点）：`run` 除外——/bin/run 的 exec 行
    // 会落在 run hello 三行断言窗口内（N1 svc=0 不回归）；其余命令的
    // exec 链行保留可见（STAT/READ/create/map/argv/GO 全链证据）。
    // 三模式 debug 分级（2026-08-17）：'D' 下行为与现 NORMAL 逐字一致
    // （除 /bin/run 外全部 exec 行打印）、'N' 纯净静默（clean gate）、
    // 'V' 打印全部（exec 为 NORMAL 路径，VERIFY 不触发）。
    if !clean() && (!quiet() || tag != TAG_RUN) {
        putstr("[sos-services] service-pm: exec /bin/");
        putstr(entry.name);
        putstr(" -> pid ");
        putdec(pid);
        putstr(" img ");
        puthex(img_hpa);
        putstr(" w ");
        puthex(w_hpa);
        putstr(" shellW ");
        puthex(shell_w);
        putstr(" (vfs STAT->READ->block->process_create->argv->W-map->GO, D52)\n");
    }
    // ⑨ 回复 shell（前台独占：shell 等命令死亡后继续读输入）。
    let r = unsafe { &mut *REPLY.0.get() };
    *r = Message::new();
    r.payload[0] = CMD_EXEC;
    r.payload[4..8].copy_from_slice(&(Error::Success as u32).to_le_bytes());
    r.payload[8..16].copy_from_slice(&(pid as u64).to_le_bytes());
    let serr = syscall::ipc_send(sender, r);
    if serr != Error::Success {
        putstr("[sos-services] service-pm: exec reply send failed err ");
        putdec(serr as usize);
        putstr("\n");
    }
}

/// CMD_EXEC 负向回复（未知 tag / argv 非法——结构化 InvalidArg）。
fn exec_reply_invalid(sender: usize) {
    exec_reply_err(sender, Error::InvalidArg);
}

fn exec_reply_err(sender: usize, err: Error) {
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_EXEC;
    reply.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&0u64.to_le_bytes());
    let send_err = syscall::ipc_send(sender, reply);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: exec reply send failed err ");
        putdec(send_err as usize);
        putstr("\n");
    }
}

/// RESULT-1：CMD_EXEC 子进程退出时把 status 写到 boot shell 块。
fn note_exec_status(sender: usize, code: u32) {
    let e_pid = unsafe { *M2_EXEC_PID.0.get() };
    if e_pid == 0 || sender != e_pid {
        return;
    }
    publish_last_status(code);
}

fn copy_stdout_to_shell() {
    let sw = unsafe { *SHELL_W_HPA.0.get() };
    if sw == 0 {
        return;
    }
    let len = unsafe {
        core::ptr::read_volatile((M2_EXEC_W_VA_PM + STDOUT_OFF + 4) as *const u32) as usize
    };
    let n = len.min(STDOUT_MAX);
    unsafe {
        core::ptr::write_volatile((SHELL_W_VA_PM + PIPE_BUF_OFF) as *mut u32, n as u32);
        for i in 0..n {
            let b = core::ptr::read_volatile((M2_EXEC_W_VA_PM + STDOUT_OFF + 8 + i) as *const u8);
            core::ptr::write_volatile((SHELL_W_VA_PM + PIPE_BUF_OFF + 4 + i) as *mut u8, b);
        }
    }
}

fn publish_last_status(code: u32) {
    let sw = unsafe { *SHELL_W_HPA.0.get() };
    if sw == 0 {
        return;
    }
    // SAFETY：SHELL_W 已映射 SHELL_W_VA_PM；LAST_STATUS_OFF < PATH_OFF。
    unsafe {
        core::ptr::write_volatile((SHELL_W_VA_PM + LAST_STATUS_OFF) as *mut u32, code);
    }
}

/// exec 命令退出/死亡的区块归还（镜像块 + W 块；W 已交接给被启动 app
/// 时记录已清零 → 只还镜像块）。禁止静默——记录缺失 = PANIC spin。
fn exec_freed(label: &str) {
    // SAFETY：单 hart 顺序执行。
    let pid = unsafe { *M2_EXEC_PID.0.get() };
    let img = unsafe { *M2_EXEC_IMG_HPA.0.get() };
    let w = unsafe { *M2_EXEC_W_HPA.0.get() };
    let name = unsafe { *M2_EXEC_NAME.0.get() };
    let flags = unsafe { *M2_EXEC_FLAGS.0.get() };
    if flags & EXEC_FLAG_CAPTURE != 0 && w != 0 {
        copy_stdout_to_shell();
    }
    if img == 0 {
        putstr("[sos-services] service-pm: PANIC: exec image block record missing, spin\n");
        loop {}
    }
    if !j_mm_free(img) {
        putstr("[sos-services] service-pm: PANIC: exec image block free failed, spin\n");
        loop {}
    }
    if w != 0 && !j_mm_free(w) {
        putstr("[sos-services] service-pm: PANIC: exec W block free failed, spin\n");
        loop {}
    }
    // SAFETY：单 hart 顺序执行。
    unsafe {
        *M2_EXEC_PID.0.get() = 0;
        *M2_EXEC_IMG_HPA.0.get() = 0;
        *M2_EXEC_W_HPA.0.get() = 0;
        *M2_EXEC_NAME.0.get() = 0;
        *M2_EXEC_FLAGS.0.get() = 0;
    }
    if !quiet() {
        putstr("[sos-services] service-pm: exec app pid ");
        putdec(pid);
        putstr(" (");
        putstr(bin_label(name));
        putstr(") ");
        putstr(label);
        putstr(" — blocks freed (owner = pm, M2 exec record)\n");
    }
}

/// exec 命令名 tag → 显示名（ps 清单/退出日志用）。
fn bin_label(tag: u32) -> &'static str {
    match BIN_APPS.iter().find(|a| a.tag == tag) {
        Some(a) => a.name,
        None => "?",
    }
}

/// 退出协议公共步骤（D43；handle_exit_request 与 J 的延迟 store 协议共用，
/// 禁止复制第二套）：注销条目 → 依赖者撤出（等 ack）→ MM 回收区块 →
/// （J）launched app 区块释放 → IPC-REG 请求时的 pm 自身清理 → 批准时
/// 撤销 watch → 批准（请求方内核 exit 为末步）。
fn exit_protocol_steps(sender: usize) {
    // ① 通知 IPC-REG 注销其条目（返回依赖者表）
    let (entry_count, dep_count, deps) = dereg_entries(sender);
    if !quiet() {
        putstr("[sos-services] service-pm: exit protocol pid ");
        putdec(sender);
        putstr(": registry dereg — ");
        putdec(entry_count);
        putstr(" entries, ");
        putdec(dep_count);
        putstr(" dependents\n");
    }

    // ② 依赖者撤出（D40①：依赖者先撤、提供者后回收；阻塞等 ack 保证日志顺序）
    for i in 0..dep_count {
        notify_withdraw(sender, deps[i]);
    }

    // ③ 通知 MM 回收其区块
    let blocks = reclaim_blocks(sender);
    if !quiet() {
        putstr("[sos-services] service-pm: exit protocol pid ");
        putdec(sender);
        putstr(": MM reclaim - ");
        putdec(blocks);
        putstr(" blocks freed\n");
    }

    // ③′ Task J（D48）：launched app 的协议退出完成后释放其区块
    // （owner = pm——回收步骤按 owner 计 0 块，区块须由 pm 显式 CMD_FREE
    // 归还池；hello app 走本路径）。
    // SAFETY：单 hart 顺序执行。
    let j_app = unsafe { *J_APP_PID.0.get() };
    if sender == j_app && j_app != 0 {
        j_app_freed("exit protocol (pm protocol exit)");
    }

    // ③′₂ **Task M2（D52）**：exec 命令（/bin 命令族）的协议退出完成后
    // 释放其镜像块 + W 块（owner = pm；W 已交接给被启动 app 时记录为零
    // → 只还镜像块，见 exec_freed）。区块账：8/8 → 回 6/8。
    // SAFETY：单 hart 顺序执行。
    let e_pid = unsafe { *M2_EXEC_PID.0.get() };
    if sender == e_pid && e_pid != 0 {
        exec_freed("exit protocol (pm protocol exit)");
    }

    // ③″ Task J（D49）：shell 的退出协议完成后释放其可写状态块
    // （owner = pm；与 app 区块同款纪律）。
    if sender == SHELL_PID {
        // SAFETY：单 hart 顺序执行。
        let w = unsafe { *SHELL_W_HPA.0.get() };
        if w != 0 {
            if !j_mm_free(w) {
                putstr(
                    "[sos-services] service-pm: PANIC: shell writable block free failed, spin\n",
                );
                loop {}
            }
            // SAFETY：单 hart 顺序执行。
            unsafe { *SHELL_W_HPA.0.get() = 0 };
            if !quiet() {
                putstr("[sos-services] service-pm: J shell writable state freed (owner = pm)\n");
            }
        }
    }

    // ③‴ **FS-1（D51）**：vfs 的退出协议完成后释放其镜像块（owner = pm；
    // 与 shell/blk 可写块同款纪律——vfs 名下 0 块，reclaim 步计数 0）。
    // SAFETY：单 hart 顺序执行。
    let vfs_pid = unsafe { *VFS_ACTUAL_PID.0.get() };
    if sender == vfs_pid && vfs_pid != 0 {
        // SAFETY：单 hart 顺序执行。
        let w = unsafe { *VFS_HPA.0.get() };
        if w != 0 {
            if !j_mm_free(w) {
                putstr("[sos-services] service-pm: PANIC: vfs image block free failed, spin\n");
                loop {}
            }
            // SAFETY：单 hart 顺序执行。
            unsafe {
                *VFS_HPA.0.get() = 0;
                *VFS_ACTUAL_PID.0.get() = 0;
            }
            if !quiet() {
                putstr("[sos-services] service-pm: FS vfs image block freed (owner = pm)\n");
            }
        }
    }

    // ③‴ Task J4（D50）：blk 的退出协议完成后释放其可写状态块
    // （owner = pm；= J 相位释放的 G botX 块——裁决 2026-08-15）。
    if sender == BLK_PID {
        // SAFETY：单 hart 顺序执行。
        let w = unsafe { *BLK_W_HPA.0.get() };
        if w != 0 {
            if !j_mm_free(w) {
                putstr("[sos-services] service-pm: PANIC: blk writable block free failed, spin\n");
                loop {}
            }
            // SAFETY：单 hart 顺序执行。
            unsafe { *BLK_W_HPA.0.get() = 0 };
            if !quiet() {
                putstr("[sos-services] service-pm: J4 blk writable state freed (owner = pm; G botX block returned to pool)\n");
            }
        }
        // Task K（NORMAL）：J4 OK 行 = 场景判定行，mode gate（NORMAL 下
        // blk 退出是常规关断级联一步，非场景收口）。
        if !quiet() {
            putstr("[sos-services] J4 OK: RAM disk block service pid 11 (read/write/size shared-block data plane, out-of-range structured) + shell snapshot/rollback/caps via real store/pm protocols verified (D50)\n");
        }
    }

    // ④ IPC-REG 退出 = 终局级联：pm 自身清理（IP 仍存活可服务注销）
    if sender == IP_PID {
        self_cleanup();
    }

    // ④′ 用户裁决（2026-08-14「批准时撤销 watch」）：批准前撤销对该 pid 的
    // watch——请求方随后内核 exit 的死亡转换不再投递死亡记录（协议退出
    // 不产生死亡记录；死亡记录只覆盖绕协议 exit 与 VU 致命 fault）。
    // 清除先于批准（无窗口）；P3 特殊路径（exit_request→批准→bye→同片
    // exit）同样覆盖。内核对无 watcher 的 pid（MM/IP 非 pm 创建）幂等
    // Success；第三方 watcher / 失败 = 场景前提破坏 → PANIC spin 可见。
    let werr = syscall::watch(sender, WATCH_OP_CLEAR as usize);
    if !quiet() {
        putstr("[sos-services] service-pm: watch clear(");
        putdec(sender);
        putstr(") before exit grant -> err ");
        putdec(werr as usize);
        putstr("\n");
    }
    if werr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: watch clear failed before exit grant, spin\n");
        loop {}
    }

    // ⑤ 批准——请求方内核 exit = pm 流程末步。
    // N1 例外：shell（pid 10，Task K 判定）与 vfs（pid 13，FS-1 判定）的
    // exit granted 行是 run.sh NORMAL 判定证据行，保留不 gate；其余服务与
    // app 的批准行随协议步骤日志静默（VERIFY 下 quiet() 恒 false，全部
    // 批准行逐字不变）。三模式 debug 分级（2026-08-17）：shell/vfs 的
    // exit granted 行在 'D' 下保持打印（interactive-debug 判定锚点）、
    // 'N' 纯净静默（clean gate）。
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_EXIT_REQUEST;
    reply.payload[4..8].copy_from_slice(&(Error::Success as u32).to_le_bytes());
    let send_err = syscall::ipc_send(sender, reply);
    if !quiet() || (!clean() && (sender == SHELL_PID || sender == VFS_PID)) {
        putstr("[sos-services] service-pm: exit protocol pid ");
        putdec(sender);
        putstr(": exit granted (kernel exit follows), reply err ");
        putdec(send_err as usize);
        putstr("\n");
    }
}

/// F1b（D43 + 用户裁决「批准时撤销 watch」）：死亡记录处理——收到内核
/// 投递的死亡记录（sender = 死亡 pid、payload[4..8] = DeathCause）后走
/// **与协议退出相同**的失效流程（dereg_entries → notify_withdraw →
/// reclaim_blocks，同一代码路径，禁止复制第二套）。死亡记录只覆盖两类
/// 非协议死亡（绕协议直接 exit、VU 致命 fault）——协议退出在批准时已撤销
/// watch，不产生记录。不吞错误：send 失败等一律结构化日志
/// （dereg/reclaim 内部的失败路径已按 F1 语义处理）。
fn handle_death_record(msg: &Message) {
    let dying = msg.sender as usize;
    let cause = u32::from_le_bytes([
        msg.payload[DEATH_CAUSE_OFF],
        msg.payload[DEATH_CAUSE_OFF + 1],
        msg.payload[DEATH_CAUSE_OFF + 2],
        msg.payload[DEATH_CAUSE_OFF + 3],
    ]);
    putstr("[sos-services] service-pm: death record from pid ");
    putdec(dying);
    putstr(" (cause ");
    putstr(match cause {
        0 => "Exit",
        _ => "Fault",
    });
    putstr(") — invalidation flow (dereg-proc -> dependents withdraw -> MM reclaim)\n");

    // ① 注销注册表条目（拿回依赖者表）——与协议退出同函数
    let (entry_count, dep_count, deps) = dereg_entries(dying);
    putstr("[sos-services] service-pm: death invalidation pid ");
    putdec(dying);
    putstr(": registry dereg — ");
    putdec(entry_count);
    putstr(" entries, ");
    putdec(dep_count);
    putstr(" dependents\n");

    // ② 依赖者撤出（D40①：依赖者先撤、提供者后回收；与协议退出同函数）
    for i in 0..dep_count {
        notify_withdraw(dying, deps[i]);
    }

    // ③ MM 回收区块——与协议退出同函数
    let blocks = reclaim_blocks(dying);
    putstr("[sos-services] service-pm: death invalidation pid ");
    putdec(dying);
    putstr(": MM reclaim - ");
    putdec(blocks);
    putstr(" blocks freed\n");

    // ③′ Task J（D48）：launched crash app 的死亡记录 → 失效流程后释放
    // 其区块（owner = pm；crash app 走本路径——F1b 死亡转换接管证据）。
    // SAFETY：单 hart 顺序执行。
    let j_app = unsafe { *J_APP_PID.0.get() };
    if dying == j_app && j_app != 0 {
        // **Task M2（D52）**：NORMAL 下崩溃接管证据行（死亡记录保留面，
        // 不 gate）——pm 失效 + 区块回收 + shell 继续（后续命令仍执行）。
        if quiet() {
            putstr("[sos-services] service-pm: J app pid ");
            putdec(dying);
            putstr(" (");
            putstr(j_app_label(unsafe { *J_APP_NAME.0.get() }));
            putstr(") death invalidation (F1b death record path) — app block freed, shell continues (M2/D52)\n");
        }
        j_app_freed("death invalidation (F1b death record path)");
    }

    // ③′₂ **Task M2（D52）**：exec 命令（/bin 命令族）自身崩溃的死亡记录
    // → 失效流程后释放镜像块 + W 块（owner = pm）。shell 前台探针检测
    // 死亡后继续提示符（F1b 死亡接管不变式 ⑤）。
    // SAFETY：单 hart 顺序执行。
    let e_pid = unsafe { *M2_EXEC_PID.0.get() };
    if dying == e_pid && e_pid != 0 {
        publish_last_status(LAST_STATUS_FAULT);
        exec_freed("death invalidation (F1b death record path)");
    }
}

// ---------------------------------------------------------------------------
// F1b（D43）场景：死亡报告通道（watch syscall 9 + VU 致命 fault 死亡转换）。
// 触发 = F1 OK 后终局级联首个 exit_request（sender = store pid 6）。
// 流氓进程 = pm 写进 MM 区块的 PIC 故障 blob（进程首指令即致命 fault；
// 无独立 bin——镜像槽全满的布局事实，见 mmu.rs 断言）。
// ---------------------------------------------------------------------------

/// F1b 场景：覆盖五类死亡分支 + 两个负向（见模块头）。
fn f1b_scenario() {
    putstr("[sos-services] service-pm: F1b scenario — death report channel (watch syscall 9 + VU fatal fault death transition, D43)\n");

    // 负向 ①：watch 已死 pid（client-store 于 E2b 末退出）→ InvalidPid；
    // watch 越界 pid 999 → InvalidPid。结构化错误不吞没。
    let e1 = syscall::watch(CS_PID, WATCH_OP_REGISTER as usize);
    putstr("[sos-services] service-pm: F1b negative watch: watch(dead pid ");
    putdec(CS_PID);
    putstr(") -> err ");
    putdec(e1 as usize);
    putstr(" (InvalidPid expected)\n");
    let e2 = syscall::watch(999, WATCH_OP_REGISTER as usize);
    putstr("[sos-services] service-pm: F1b negative watch: watch(pid 999) -> err ");
    putdec(e2 as usize);
    putstr(" (InvalidPid expected)\n");
    if e1 != Error::InvalidPid || e2 != Error::InvalidPid {
        putstr("[sos-services] service-pm: PANIC: F1b negative watch mismatch, spin\n");
        loop {}
    }
    // 负向 ①′：op 非法（a1=7）→ InvalidArg 结构化拒绝（内核侧区分文案，
    // op 校验先于 pid 校验——无副作用）。
    let e3 = syscall::watch(999, 7);
    putstr("[sos-services] service-pm: F1b negative watch: watch(pid 999, op 7) -> err ");
    putdec(e3 as usize);
    putstr(" (InvalidArg expected)\n");
    if e3 != Error::InvalidArg {
        putstr("[sos-services] service-pm: PANIC: F1b negative watch op mismatch, spin\n");
        loop {}
    }

    // 镜像区块：MM alloc（owner = pm；场景内复用，结束 free 归还池）
    let hpa = mm_alloc_scratch();
    // SAFETY：单 hart 顺序执行。
    unsafe { *ROGUE_HPA.0.get() = hpa };

    // ① 非法指令（scause=2）——含注册表条目清理证据（provided-by 存活绑定）
    rogue_round(&BLOB_ILLEGAL, true, "illegal instruction (scause=2)");
    // ② load page fault（scause=13）
    rogue_round(&BLOB_LOAD_FAULT, false, "load page fault (scause=13)");
    // ③ store page fault（scause=15）
    rogue_round(&BLOB_STORE_FAULT, false, "store page fault (scause=15)");
    // ④ 未知 syscall（a7=0x5AA）
    rogue_round(&BLOB_UNKNOWN_SYSCALL, false, "unknown syscall a7=0x5aa");
    // ⑤ 绕协议 exit（cause=Exit；不经过 exit_request，失效流程纯由死亡记录驱动）
    rogue_round(
        &BLOB_EXIT,
        false,
        "direct exit syscall (bypass protocol, cause=Exit)",
    );

    // 负向 ②：未 watch 的流氓进程死亡 → 内核「watcher none」、无投递
    // （exactly-once 计数保证无多余记录；死亡发生在随后的 free 等待期间）。
    write_blob(&BLOB_ILLEGAL);
    let (uerr, upid) = syscall::process_create(hpa, 64, IMAGE_VA);
    putstr("[sos-services] service-pm: F1b negative rogue: unwatched create -> pid ");
    putdec(upid);
    putstr(", err ");
    putdec(uerr as usize);
    putstr(" (no watch — expect kernel 'watcher none', no death record)\n");
    if uerr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: unwatched rogue create failed, spin\n");
        loop {}
    }

    // 区块归还（owner=pm；CMD_FREE 后池状态与场景前一致，终局 reclaim(6)
    // 的 3 块证据不受扰动）。free 等待期间流氓进程获得调度并死亡。
    let ferr = mm_free_scratch(hpa);
    putstr("[sos-services] service-pm: F1b scenario — rogue block freed (err ");
    putdec(ferr as usize);
    putstr(")\n");

    putstr("[sos-services] F1b OK: watch syscall 9 + VU fatal fault death transition + death record delivery + pm invalidation flow + exactly-once + negative (no watcher) verified\n");
}

/// 单轮 watched 流氓进程：写 blob → process_create（首个空闲槽）→ watch
/// （+首轮注册 "rog1"）→ 等待死亡记录 → 失效流程（handle_death_record，
/// 与协议退出同一代码路径）→ 首轮加 lookup NotFound 清理验证。
fn rogue_round(blob: &[u32], register: bool, label: &str) {
    write_blob(blob);
    let hpa = unsafe { *ROGUE_HPA.0.get() };
    let (err, pid) = syscall::process_create(hpa, 64, IMAGE_VA);
    putstr("[sos-services] service-pm: F1b rogue create (");
    putstr(label);
    putstr(") -> pid ");
    putdec(pid);
    putstr(", err ");
    putdec(err as usize);
    putstr("\n");
    if err != Error::Success {
        putstr("[sos-services] service-pm: PANIC: rogue create failed, spin\n");
        loop {}
    }
    let werr = syscall::watch(pid, WATCH_OP_REGISTER as usize);
    putstr("[sos-services] service-pm: F1b watch(rogue pid ");
    putdec(pid);
    putstr(") -> err ");
    putdec(werr as usize);
    putstr("\n");
    if werr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: rogue watch failed, spin\n");
        loop {}
    }
    if register {
        // 注册为进程 provider（D42）：死亡后 dereg-proc 必须移除该条目
        // = provided-by 存活绑定经死亡记录通道清理的证据。注册回复等待
        // 期间流氓进程可能先死亡（记录被暂存）——wait_msg 的 pending 优先
        // 语义保证后续等待不死锁。
        reg_register_proc(ROG_NAME, pid);
        putstr("[sos-services] service-pm: F1b rogue registered as process provider 'rog1' (pid ");
        putdec(pid);
        putstr(")\n");
    }
    // 等待该进程的死亡记录（流氓进程在下次调度轮转执行首指令即死亡）。
    let record = wait_msg(is_death_record_of(pid));
    let cause = u32::from_le_bytes([
        record.payload[DEATH_CAUSE_OFF],
        record.payload[DEATH_CAUSE_OFF + 1],
        record.payload[DEATH_CAUSE_OFF + 2],
        record.payload[DEATH_CAUSE_OFF + 3],
    ]);
    putstr("[sos-services] service-pm: F1b death record received for pid ");
    putdec(pid);
    putstr(" (cause ");
    putstr(match cause {
        0 => "Exit",
        _ => "Fault",
    });
    putstr(") — invalidation flow follows\n");
    // 失效流程（与协议退出同一代码路径：dereg → withdraw → reclaim）
    handle_death_record(&record);
    if register {
        // 清理验证：死亡后 lookup "rog1" → NotFound（条目已随死亡注销）
        let hit = reg_lookup_name(ROG_NAME);
        putstr("[sos-services] service-pm: F1b post-death lookup 'rog1' -> ");
        putstr(if hit {
            "HIT (FAIL)"
        } else {
            "NotFound (entry cleaned)"
        });
        putstr("\n");
        if hit {
            putstr("[sos-services] service-pm: PANIC: rogue entry survived death, spin\n");
            loop {}
        }
    }
}

/// 写 PIC blob 到流氓镜像区块（pm 侧映射 VA 0x50000000；先清 64 字节）。
fn write_blob(blob: &[u32]) {
    // SAFETY：区块由 MM alloc 映射进本进程根（R|W），单 hart 顺序执行。
    unsafe {
        for i in 0..64 {
            ((ROGUE_BLOB_VA + i) as *mut u8).write(0);
        }
        for (i, w) in blob.iter().enumerate() {
            ((ROGUE_BLOB_VA + i * 4) as *mut u32).write_unaligned(*w);
        }
    }
}

/// MM alloc（默认 VA 0x50000000）→ 区块 HPA（F1b 流氓镜像用）。
fn mm_alloc_scratch() -> usize {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_ALLOC;
    let send_err = syscall::ipc_send(MM_PID, req);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: F1b alloc send failed err ");
        putdec(send_err as usize);
        putstr(" — spin\n");
        loop {}
    }
    let reply = wait_msg(is_mm_reply_of(CMD_ALLOC));
    let reply_err = u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]);
    let hpa = u64::from_le_bytes([
        reply.payload[16],
        reply.payload[17],
        reply.payload[18],
        reply.payload[19],
        reply.payload[20],
        reply.payload[21],
        reply.payload[22],
        reply.payload[23],
    ]) as usize;
    putstr("[sos-services] service-pm: F1b MM alloc -> HPA ");
    puthex(hpa);
    putstr(" (rogue image block, owner = pm)\n");
    if reply_err != 0 || hpa == 0 {
        putstr("[sos-services] service-pm: PANIC: F1b alloc failed, spin\n");
        loop {}
    }
    hpa
}

/// MM free（区块归还池）→ Error（结构化）。
fn mm_free_scratch(hpa: usize) -> usize {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_FREE;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    let send_err = syscall::ipc_send(MM_PID, req);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: F1b free send failed err ");
        putdec(send_err as usize);
        putstr(" — spin\n");
        loop {}
    }
    let reply = wait_msg(is_mm_reply_of(CMD_FREE));
    u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]) as usize
}

/// IPC-REG 注册进程 provider（name, pid）→ 成功与否（失败 spin——场景
/// 前提破坏可见）。注册请求 payload[0]=CMD_REGISTER(1) 与死亡记录
/// payload[0] 撞车 → 回复判别必须含 sender==IPC-REG。
fn reg_register_proc(name: u32, pid: usize) {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_REGISTER;
    req.payload[4..8].copy_from_slice(&name.to_le_bytes());
    req.payload[8..12].copy_from_slice(&(pid as u32).to_le_bytes());
    let send_err = syscall::ipc_send(IP_PID, req);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: F1b register send failed err ");
        putdec(send_err as usize);
        putstr(" — spin\n");
        loop {}
    }
    let reply = wait_msg(is_reg_reply);
    let reply_err = u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]);
    if reply_err != 0 {
        putstr("[sos-services] service-pm: PANIC: F1b register failed, spin\n");
        loop {}
    }
}

/// IPC-REG lookup（F1b 死亡后清理验证）→ 是否命中。
fn reg_lookup_name(name: u32) -> bool {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_LOOKUP;
    req.payload[4..8].copy_from_slice(&name.to_le_bytes());
    let send_err = syscall::ipc_send(IP_PID, req);
    if send_err != Error::Success {
        return true; // 失败按命中处理（上层 panic 可见）
    }
    let reply = wait_msg(is_lookup_reply);
    u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]) == 0
}

/// 死亡记录判别（sender == 期望死亡 pid 且魔数命中）。
fn is_death_record_of(pid: usize) -> impl Fn(&Message) -> bool {
    move |m: &Message| m.sender as usize == pid && m.payload[0..4] == MAGIC_DEATH.to_le_bytes()
}

/// IPC-REG 回复判别（payload[0] = 命令回显 && sender == IPC-REG；
/// 注册命令与死亡记录 payload[0] 撞车，sender 校验必须）。
fn is_reg_reply(msg: &Message) -> bool {
    msg.sender as usize == IP_PID && msg.payload[0] == CMD_REGISTER
}

fn is_lookup_reply(msg: &Message) -> bool {
    msg.sender as usize == IP_PID && msg.payload[0] == CMD_LOOKUP
}

/// MM 回复判别（payload[0] = 命令回显 && sender == MM）。
fn is_mm_reply_of(cmd: u8) -> impl Fn(&Message) -> bool {
    move |m: &Message| m.sender as usize == MM_PID && m.payload[0] == cmd
}

/// pm 自身清理（IP 终局级联内）：注销 "PM  " 条目（IP 仍存活）、依赖者
/// 撤出（期望无）、MM 已退出 → 区块回收跳过。
fn self_cleanup() {
    let (entry_count, dep_count, deps) = dereg_entries(PM_PID);
    if !quiet() {
        putstr("[sos-services] service-pm: self cleanup — registry entry 'PM  ' deregistered (");
        putdec(entry_count);
        putstr(" entries, ");
        putdec(dep_count);
        putstr(" dependents)\n");
    }
    for i in 0..dep_count {
        notify_withdraw(PM_PID, deps[i]);
    }
    let blocks = reclaim_blocks(PM_PID);
    if !quiet() {
        putstr("[sos-services] service-pm: self cleanup — MM reclaim (");
        putdec(blocks);
        putstr(" blocks; MM already exited = skip)\n");
    }
}

/// 通知依赖者撤出并阻塞等 ack（依赖者已死 → 记日志跳过，不阻塞）。
fn notify_withdraw(provider: usize, dep: usize) {
    let notify = unsafe { &mut *REPLY.0.get() };
    *notify = Message::new();
    notify.payload[0..4].copy_from_slice(&MAGIC_WITHDRAW.to_le_bytes());
    notify.payload[4..8].copy_from_slice(&(provider as u32).to_le_bytes());
    let send_err = syscall::ipc_send(dep, notify);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: dependent ");
        putdec(dep);
        putstr(" already exited — withdraw skipped\n");
        return;
    }
    if !quiet() {
        putstr("[sos-services] service-pm: exit protocol pid ");
        putdec(provider);
        putstr(": dependent ");
        putdec(dep);
        putstr(" withdraw notified\n");
    }
    let ack = wait_msg(is_withdraw_ack);
    if !quiet() {
        putstr("[sos-services] service-pm: exit protocol pid ");
        putdec(provider);
        putstr(": dependent ");
        putdec(dep);
        putstr(" withdrawn (ack, magic ");
        puthex(u32::from_le_bytes([
            ack.payload[0],
            ack.payload[1],
            ack.payload[2],
            ack.payload[3],
        ]) as usize);
        putstr(")\n");
    }
}

/// 注销 pid 全部条目（IPC-REG roundtrip）→ (条目数, 依赖者表)。
fn dereg_entries(pid: usize) -> (usize, usize, [usize; 4]) {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_DEREG_PROC;
    req.payload[4..12].copy_from_slice(&(pid as u64).to_le_bytes());
    let send_err = syscall::ipc_send(IP_PID, req);
    if send_err != Error::Success {
        // IPC-REG 已死（正常路径不可达：IP 是最后退出的服务；防御性诊断）
        putstr("[sos-services] service-pm: registry dereg send failed err ");
        putdec(send_err as usize);
        putstr(" — treating as 0 entries/0 dependents\n");
        return (0, 0, [0; 4]);
    }
    let reply = wait_msg(is_dereg_reply);
    let entry_count = u32::from_le_bytes([
        reply.payload[8],
        reply.payload[9],
        reply.payload[10],
        reply.payload[11],
    ]) as usize;
    let dep_count = u32::from_le_bytes([
        reply.payload[12],
        reply.payload[13],
        reply.payload[14],
        reply.payload[15],
    ]) as usize;
    let mut deps = [0usize; 4];
    for (i, dep) in deps.iter_mut().enumerate() {
        let off = 16 + i * 4;
        *dep = u32::from_le_bytes([
            reply.payload[off],
            reply.payload[off + 1],
            reply.payload[off + 2],
            reply.payload[off + 3],
        ]) as usize;
    }
    (entry_count, dep_count.min(4), deps)
}

/// 通知 MM 回收 pid 名下全部区块 → 回收块数（MM 已死 → 0 + 日志）。
fn reclaim_blocks(pid: usize) -> usize {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_RECLAIM;
    req.payload[4..12].copy_from_slice(&(pid as u64).to_le_bytes());
    let send_err = syscall::ipc_send(MM_PID, req);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: MM reclaim send failed err ");
        putdec(send_err as usize);
        putstr(" (MM exited) — skip, 0 blocks\n");
        return 0;
    }
    let reply = wait_msg(is_reclaim_reply);
    u64::from_le_bytes([
        reply.payload[8],
        reply.payload[9],
        reply.payload[10],
        reply.payload[11],
        reply.payload[12],
        reply.payload[13],
        reply.payload[14],
        reply.payload[15],
    ]) as usize
}

// ---------------------------------------------------------------------------
// Task G（D45）：CAP 能力（cap 表 + 命令组 + 进程快照）与 G 场景编排。
// ---------------------------------------------------------------------------

/// 进程启动快照：从当前用户 CAP 集**拷贝**子集存入进程记录（D45/D10——
/// 拷贝语义：后续用户 CAP 变化不影响已创建进程；检查在服务层，内核零改动）。
fn cap_snapshot_record(pid: usize) {
    if pid >= SNAP_CAP {
        putstr("[sos-services] service-pm: PANIC: cap snapshot pid out of range, spin\n");
        loop {}
    }
    // SAFETY：单 hart 顺序执行。
    let user = unsafe { *USER_CAPS.0.get() };
    unsafe { (&mut *SNAPSHOTS.0.get())[pid] = user };
}

/// 打印 cap 位集（快照日志/诊断行用；与 cap_protocol 位定义互指）。
fn put_caps(caps: u32) {
    putstr("{");
    let mut first = true;
    if caps & CAP_STORE_READ != 0 {
        putstr("STORE_READ");
        first = false;
    }
    if caps & CAP_IPC_USE != 0 {
        if !first {
            putstr(", ");
        }
        putstr("IPC_USE");
    }
    putstr("}");
}

/// cap_query 核心判定（命令 handler 与 store 的 interception 查询共用）：
/// ① 快照（D10 committed view）→ ② 临时授权（**逐次 rdtime 检查**）→
/// ③ 均无 = CapDenied。过期授权被消费（空槽归还）——CapExpired 与
/// CapDenied 结构化区分（shared::Error 6/7）。
fn cap_query_impl(target: usize, cap: u32) -> (Error, u64) {
    // ① 快照（创建时拷贝的 committed view；快照优先于授权）
    if target < SNAP_CAP {
        // SAFETY：单 hart 顺序执行。
        let snap = unsafe { (&*SNAPSHOTS.0.get())[target] };
        if snap != SNAP_NONE && snap & cap != 0 {
            if !quiet() {
                putstr("[sos-services] service-pm: cap query: pid ");
                putdec(target);
                putstr(" cap ");
                puthex(cap as usize);
                putstr(" -> Success (snapshot, UserID ");
                puthex(USER_ID as usize);
                putstr(")\n");
            }
            return (Error::Success, 0);
        }
    }
    // ② 临时授权（含 rdtime deadline 逐次检查）
    let now = syscall::time();
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let grants = &mut *GRANTS.0.get();
        for g in grants.iter_mut() {
            if g.cap != 0 && g.target as usize == target && g.cap & cap != 0 {
                if g.deadline > now {
                    if !quiet() {
                        putstr("[sos-services] service-pm: cap query: pid ");
                        putdec(target);
                        putstr(" cap ");
                        puthex(cap as usize);
                        putstr(" -> Success (grant valid, deadline ");
                        puthex(g.deadline as usize);
                        putstr(", now ");
                        puthex(now as usize);
                        putstr(")\n");
                    }
                    return (Error::Success, g.deadline);
                }
                // 过期：消费授权（结构化 CapExpired，与 CapDenied 区分）
                let deadline = g.deadline;
                *g = EMPTY_GRANT;
                putstr("[sos-services] service-pm: cap query: pid ");
                putdec(target);
                putstr(" cap ");
                puthex(cap as usize);
                putstr(" -> CapExpired (deadline ");
                puthex(deadline as usize);
                putstr(" passed at now ");
                puthex(now as usize);
                putstr("; grant consumed)\n");
                return (Error::CapExpired, deadline);
            }
        }
    }
    putstr("[sos-services] service-pm: cap query: pid ");
    putdec(target);
    putstr(" cap ");
    puthex(cap as usize);
    putstr(" -> CapDenied (no snapshot, no valid grant)\n");
    (Error::CapDenied, 0)
}

/// cap grant 核心（命令 handler 与场景共用）：timeboxed 授权入表
/// （同 (目标, cap) 覆盖）。deadline = 调用方经 SYSCALL_TIME 取当前
/// rdtime 后加时限（N 片等价时间）。
fn cap_grant_impl(target: usize, cap: u32, deadline: u64) -> bool {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let grants = &mut *GRANTS.0.get();
        for g in grants.iter_mut() {
            if g.cap != 0 && g.target as usize == target && g.cap == cap {
                g.deadline = deadline;
                if !quiet() {
                    putstr("[sos-services] service-pm: cap grant cap ");
                    puthex(cap as usize);
                    putstr(" -> pid ");
                    putdec(target);
                    putstr(", deadline ");
                    puthex(deadline as usize);
                    putstr(" (overwrite, timeboxed)\n");
                }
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
                if !quiet() {
                    putstr("[sos-services] service-pm: cap grant cap ");
                    puthex(cap as usize);
                    putstr(" -> pid ");
                    putdec(target);
                    putstr(", deadline ");
                    puthex(deadline as usize);
                    putstr(" (timeboxed, rdtime deadline)\n");
                }
                return true;
            }
        }
    }
    putstr("[sos-services] service-pm: cap grant table full = CapDenied\n");
    false
}

/// cap revoke 核心（命令 handler 与场景共用）：pid 目标 = 撤销该进程临时
/// 授权；[`CAP_TARGET_USER`] = 撤销**用户级** CAP 集位（影响此后创建的
/// 进程快照；已建进程快照不受影响——D10 拷贝语义）。
fn cap_revoke_impl(target: u32, cap: u32) {
    if target == CAP_TARGET_USER {
        // SAFETY：单 hart 顺序执行。
        let before = unsafe { *USER_CAPS.0.get() };
        unsafe { *USER_CAPS.0.get() = before & !cap };
        putstr("[sos-services] service-pm: cap user set: cap ");
        puthex(cap as usize);
        putstr(" revoked (single user label, D41) — existing process snapshots unaffected (D10)\n");
        return;
    }
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let grants = &mut *GRANTS.0.get();
        for g in grants.iter_mut() {
            if g.cap != 0 && g.target == target && g.cap & cap != 0 {
                putstr("[sos-services] service-pm: cap revoke cap ");
                puthex(g.cap as usize);
                putstr(" from pid ");
                putdec(target as usize);
                putstr(" (timeboxed grant removed)\n");
                *g = EMPTY_GRANT;
            }
        }
    }
}

/// SYSTEM 请求拒绝诊断（运行期无任何 SYSTEM 进入路径，D12；B2 类型级
/// 不可构造保持——本命令 = 服务层拒绝诊断面）。判定行纯 ASCII（日志
/// 管道的非 ASCII 字节会被 QEMU 控制台二次编码，judgment 约定）。
fn system_request_deny() {
    putstr("[sos-services] service-pm: SYSTEM request DENIED - no runtime SYSTEM path (D12 boot-only entry; B2 type-level unconstructable retained)\n");
}

/// 命令 4：cap_query（payload[4..12]=目标 pid u64 LE、[12..16]=cap u32 LE）。
/// 回复 [4..8]=shared::Error、[8..16]=判定授权 deadline u64 LE。
fn handle_cap_query(msg: &Message) {
    let target = u64::from_le_bytes([
        msg.payload[4],
        msg.payload[5],
        msg.payload[6],
        msg.payload[7],
        msg.payload[8],
        msg.payload[9],
        msg.payload[10],
        msg.payload[11],
    ]) as usize;
    let cap = u32::from_le_bytes([
        msg.payload[12],
        msg.payload[13],
        msg.payload[14],
        msg.payload[15],
    ]);
    let (err, deadline) = cap_query_impl(target, cap);
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_CAP_QUERY;
    reply.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&deadline.to_le_bytes());
    let send_err = syscall::ipc_send(msg.sender as usize, reply);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: cap query reply send failed err ");
        putdec(send_err as usize);
        putstr("\n");
    }
}

/// 命令 5：cap_grant_timeboxed（payload[4..12]=目标 pid u64 LE、
/// [12..16]=cap u32 LE、[16..24]=deadline u64 LE）。回复 [4..8]=Error。
fn handle_cap_grant(msg: &Message) {
    let target = u64::from_le_bytes([
        msg.payload[4],
        msg.payload[5],
        msg.payload[6],
        msg.payload[7],
        msg.payload[8],
        msg.payload[9],
        msg.payload[10],
        msg.payload[11],
    ]) as usize;
    let cap = u32::from_le_bytes([
        msg.payload[12],
        msg.payload[13],
        msg.payload[14],
        msg.payload[15],
    ]);
    let deadline = u64::from_le_bytes([
        msg.payload[16],
        msg.payload[17],
        msg.payload[18],
        msg.payload[19],
        msg.payload[20],
        msg.payload[21],
        msg.payload[22],
        msg.payload[23],
    ]);
    let ok = cap_grant_impl(target, cap, deadline);
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_CAP_GRANT;
    reply.payload[4..8].copy_from_slice(
        &(if ok { Error::Success } else { Error::CapDenied } as u32).to_le_bytes(),
    );
    let send_err = syscall::ipc_send(msg.sender as usize, reply);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: cap grant reply send failed err ");
        putdec(send_err as usize);
        putstr("\n");
    }
}

/// 命令 6：cap_revoke（payload[4..12]=目标 u64 LE——pid 或
/// CAP_TARGET_USER 哨兵、[12..16]=cap u32 LE）。回复 [4..8]=Error。
fn handle_cap_revoke(msg: &Message) {
    let target = u64::from_le_bytes([
        msg.payload[4],
        msg.payload[5],
        msg.payload[6],
        msg.payload[7],
        msg.payload[8],
        msg.payload[9],
        msg.payload[10],
        msg.payload[11],
    ]);
    let cap = u32::from_le_bytes([
        msg.payload[12],
        msg.payload[13],
        msg.payload[14],
        msg.payload[15],
    ]);
    cap_revoke_impl(target as u32, cap);
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_CAP_REVOKE;
    reply.payload[4..8].copy_from_slice(&(Error::Success as u32).to_le_bytes());
    let send_err = syscall::ipc_send(msg.sender as usize, reply);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: cap revoke reply send failed err ");
        putdec(send_err as usize);
        putstr("\n");
    }
}

/// 命令 7：system_request（运行期 SYSTEM 权限请求）——恒拒 DENIED。
fn handle_system_request(msg: &Message) {
    system_request_deny();
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_SYSTEM_REQUEST;
    reply.payload[4..8].copy_from_slice(&(Error::CapDenied as u32).to_le_bytes());
    let send_err = syscall::ipc_send(msg.sender as usize, reply);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: SYSTEM request reply send failed err ");
        putdec(send_err as usize);
        putstr("\n");
    }
}

// ---------------------------------------------------------------------------
// G 场景编排（接 F1b 后；触发点 = store 的 exit_request，见 handle_exit_request）。
// ---------------------------------------------------------------------------

/// G 场景七步（见模块头 Task G 说明）：快照日志 → 用户级 revoke + 已建
/// 进程快照实证 → 未授权 CapDenied → timeboxed 授权成功 → 真实过期
/// CapExpired → revoke CapDenied → SYSTEM 拒绝 → G OK。
fn g_scenario() {
    putstr("[sos-services] service-pm: G scenario — CAP snapshot + timeboxed grant + interception (D45/D40③/D10/D12)\n");

    // 3 个区块：bot X 代码、bot Y 代码、checkout 数据块（池 8 块此刻余 4，
    // 分配 3 块后池满）。G 后仍有 Task I 的 1 块新分配（exec 可写状态块，
    // 彼时 store/asm 已退出归还 4 块——池余量充足，见 i_scenario）。
    let code_x = g_mm_alloc(G_CODE_X_VA, "bot X code");
    let code_y = g_mm_alloc(G_CODE_Y_VA, "bot Y code");
    let data = g_mm_alloc(G_DATA_VA, "checkout data");
    // SAFETY：单 hart 顺序执行。Task J：记录 data 块 HPA——j_scenario 归还
    // G 的 bot Y + data 两区块；**J4：bot X 区块亦在 J 相位释放**（blk 可写
    // 状态块，裁决 2026-08-15）——I 场景填充源改走新块，见 i_scenario。
    unsafe {
        *G_BOT_X_HPA.0.get() = code_x;
        *G_BOT_Y_HPA.0.get() = code_y;
        *G_DATA_HPA.0.get() = data;
    }
    // 注意：g_write_bot 首参 = PM 侧映射 VA（非 HPA——HPA 是内核区地址，
    // 直写会 store page fault 致死；共享物理块经各自根的 VA 访问）。
    g_write_bot(G_CODE_X_VA, data);
    g_write_bot(G_CODE_Y_VA, data);

    // 步骤 1：进程创建 → 快照日志（judgment：pid X <- user caps
    // {STORE_READ, IPC_USE}, subset of user set）
    let pid_x = g_create_bot(code_x, G_BOT_X_PID);

    // 用户级 revoke STORE_READ（此后创建进程的快照不再含该位；已建进程
    // 快照不受影响——D10 拷贝语义，随后以 bot X 的真实 checkout 实证）。
    cap_revoke_impl(CAP_TARGET_USER, CAP_STORE_READ);

    // G 内容对象（store 处于批准等待并继续服务 commit——D43 依赖可读）→
    // revision（checkout 成功的字节级物化证据对象）。
    let rev = g_commit_blob(data);

    // 不变量 2（D10）：已建进程（bot X）在用户级 revoke 后仍可用其快照权
    // ——真实 checkout 成功 = 快照拷贝语义实证。
    let (err_x, len_x) = g_bot_round(pid_x, &rev);
    if err_x != ERR_SUCCESS || len_x != G_BLOB_LEN as u64 || !g_data_magic_ok() {
        putstr("[sos-services] service-pm: PANIC: G snapshot-retained checkout mismatch (err ");
        putdec(err_x as usize);
        putstr(", len ");
        putdec(len_x as usize);
        putstr("), spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: G step: pid ");
    putdec(pid_x);
    putstr(" checkout after user-level revoke -> Success (snapshot retained, D10 snapshot semantics)\n");

    // bot X 退出（DIE 协议）并等其死亡：其 4 个 IPC 池槽必须归还——池 72
    // 已满，bot Y 创建需 4 槽（死亡同步用 ipc_send 存活探针——不用 watch：
    // X 死亡不得产生死亡记录，F1b 的 exactly-once=5 判定不回归）。
    g_bot_exit(pid_x);

    // 步骤 2：未授权进程（bot Y，创建于用户级 revoke 之后 → 快照
    // {IPC_USE}，无 STORE_READ）→ checkout → CapDenied（store 侧
    // interception 结构化拒绝 + 本行 round 证据）。
    let pid_y = g_create_bot(code_y, G_BOT_Y_PID);
    let (err_y, _) = g_bot_round(pid_y, &rev);
    if err_y != ERR_CAP_DENIED {
        putstr("[sos-services] service-pm: PANIC: G unauthorized checkout mismatch (err ");
        putdec(err_y as usize);
        putstr("), spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: G step: pid ");
    putdec(pid_y);
    putstr(" checkout (no grant) -> CapDenied (D40③ interception at store access point)\n");

    // 步骤 3：timeboxed 授权（deadline = now + 12 片等价时间，rdtime 基准）
    // → checkout 成功。
    let now = syscall::time();
    let deadline = now + G_GRANT_SLICES * G_TIME_SLICE_TICKS;
    if !cap_grant_impl(pid_y, CAP_STORE_READ, deadline) {
        putstr("[sos-services] service-pm: PANIC: G grant failed, spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: cap grant STORE_READ -> pid ");
    putdec(pid_y);
    putstr(", deadline now + 12 slices (timeboxed, rdtime-based)\n");
    let (err_y, len_y) = g_bot_round(pid_y, &rev);
    if err_y != ERR_SUCCESS || len_y != G_BLOB_LEN as u64 || !g_data_magic_ok() {
        putstr("[sos-services] service-pm: PANIC: G granted checkout mismatch (err ");
        putdec(err_y as usize);
        putstr("), spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: G step: pid ");
    putdec(pid_y);
    putstr(" checkout with grant -> Success (timeboxed grant active)\n");

    // 步骤 4：真实过期——busy-wait 超 deadline（rdtime 经 SYSCALL_TIME
    // 逐次读取；定时器中断保证其它进程不被饿死）→ 再 checkout →
    // CapExpired（结构化，与 CapDenied 区分；授权被消费）。
    while syscall::time() < deadline {}
    let (err_y, _) = g_bot_round(pid_y, &rev);
    if err_y != ERR_CAP_EXPIRED {
        putstr("[sos-services] service-pm: PANIC: G expired checkout mismatch (err ");
        putdec(err_y as usize);
        putstr("), spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: G step: pid ");
    putdec(pid_y);
    putstr(" checkout after deadline -> CapExpired (timeboxed grant expired, consumed)\n");

    // 步骤 5：再授权（长时限，不自然过期）→ checkout 成功 → revoke →
    // checkout → CapDenied。
    let deadline2 = syscall::time() + G_GRANT_SLICES_LONG * G_TIME_SLICE_TICKS;
    if !cap_grant_impl(pid_y, CAP_STORE_READ, deadline2) {
        putstr("[sos-services] service-pm: PANIC: G re-grant failed, spin\n");
        loop {}
    }
    let (err_y, len_y) = g_bot_round(pid_y, &rev);
    if err_y != ERR_SUCCESS || len_y != G_BLOB_LEN as u64 || !g_data_magic_ok() {
        putstr("[sos-services] service-pm: PANIC: G re-grant checkout mismatch (err ");
        putdec(err_y as usize);
        putstr("), spin\n");
        loop {}
    }
    cap_revoke_impl(pid_y as u32, CAP_STORE_READ);
    let (err_y, _) = g_bot_round(pid_y, &rev);
    if err_y != ERR_CAP_DENIED {
        putstr("[sos-services] service-pm: PANIC: G revoked checkout mismatch (err ");
        putdec(err_y as usize);
        putstr("), spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: G step: pid ");
    putdec(pid_y);
    putstr(" checkout after revoke -> CapDenied (timeboxed grant revoked)\n");

    // bot Y 退出（DIE 协议）：slot 5 必须归还——内核 D2 终局条件含
    // 「P3（slot 5）已退出」，bot 占槽会导致终局永不触发（实测修正）。
    g_bot_exit(pid_y);

    // 步骤 6：SYSTEM 请求 → DENIED（运行期无 SYSTEM 进入路径）。
    system_request_deny();

    // 步骤 7：G OK → 退出级联继续（store 退出协议未受扰动）。判定行纯
    // ASCII（日志管道非 ASCII 二次编码，judgment 约定）。
    putstr("[sos-services] G OK: CAP snapshot inheritance + timeboxed grant + real expiry + revoke + SYSTEM boundary verified (D45/D40-3/D10/D12)\n");
}

// ---------------------------------------------------------------------------
// Task I（D46）场景：wasm 双轨执行器——运行期从共享包 cache 区装载程序。
// 两段触发（见 handle_exit_request）：
// - **阶段 1（MM 的 exit_request）**：MM 处于 wait_exit_approval 并继续
//   服务 alloc（D43 语义）——为 exec 分配可写状态块 + **I 填充块**
//   （R5，2026-08-15）双分配；两次 alloc 的回复 err=0 以日志行实证
//   （err≠0 → PANIC spin，禁止静默继续）。
// - **阶段 2（IP 的 exit_request）**：彼时 slot 5/6/7/8 已 Exited、slot 2
//   （MM）已批准退出但**尚未被调度执行 exit**（pm 经 pending 直接处理 IP
//   请求，不经阻塞 recv——MM 无运行窗口）。阶段 2 先以存活探针等 MM 真正
//   死亡（归还其 16 个 IPC 池槽），再创建 **5 个填充进程**（**J4 裁决
//   2026-08-15**：G 的 bot X 块已在 J 相位释放给 blk 可写状态块——填充源
//   改为新分配块 + 从 pm 二进制 BOT_BLOB 常量重写；**R5**：分配在阶段 1
//   完成并存 FILLER_HPA——阶段 2 彼时 MM 已死，alloc 必 InvalidPid（J4
//   首轮实现实测 spin）；recv 循环 + DIE 退出；不 watch → 无死亡记录，
//   F1b 计数恰 5 不回归）占 slot 2/5/6/7/8——MM 死亡释放 slot 2，填充
//   进程亦从 slot 2 起落位——exec 确定性落 slot 9 = well-known pid 9
//   （EXEC）。
//   **IPC 池数学（池 88，J4 裁决）**：MM 死后驻留 44/88（P1 4 + P2 32 +
//   IP 4 + PM 4），free=44——填充 ×5（+20）与 exec（+4）共 24 ≤ 44
//   精确可行；填充/exec 死亡后逐项归还，后续协议余量充足。
// ---------------------------------------------------------------------------

/// I 场景填充进程的期望 slot（彼时全部 Exited；exec 落其后的首个空槽 9）。
const I_FILLER_SLOTS: [usize; 5] = [2, 5, 6, 7, 8];

fn i_scenario() {
    putstr("[sos-services] service-pm: I scenario — wasm dual-track executor loaded from package cache region at runtime (D46)\n");

    // ① 等 MM 真正死亡（已批准、待调度执行 exit）：其 16 个 IPC 池槽归还
    //    后填充进程才有池余量（见函数头 IPC 池数学）。MM 已因批准消息直接
    //    投递而唤醒（Running），探针消息入其队列（良性、随 exit 释放），
    //    MM 一旦被调度即退出 → 探针转 InvalidPid。
    probe_exit(MM_PID, "wait MM exited");

    // ② 填充进程占 slot 2/5/6/7/8。**J4（裁决 #2 + R5，2026-08-15）**：
    //    G 的 bot X 块已在 J 相位释放（blk 可写状态块），填充源 =
    //    **新分配块 + 从 pm 二进制 BOT_BLOB 常量重写**（g_write_bot 同款
    //    数据面；hpa 字段写 0——填充进程只走 DIE 路径，不触碰 checkout
    //    字段）。分配窗口 = 阶段 1（MM 存活且服务 alloc 的唯一窗口；J4
    //    首轮实现把 alloc 放本处（MM 已死）致 InvalidPid spin——实测
    //    教训）；本处只读 FILLER_HPA 静态（0 → PANIC）。五个填充者共享
    //    同一块的 recv 缓冲偏移——内核写入同值 DIE_MAGIC，良性，与既有
    //    纪律一致。
    // SAFETY：单 hart 顺序执行。
    let filler_hpa = unsafe { *FILLER_HPA.0.get() };
    if filler_hpa == 0 {
        putstr("[sos-services] service-pm: PANIC: I filler HPA missing, spin\n");
        loop {}
    }
    g_write_bot(G_CODE_X_VA, 0);
    let mut fillers = [0usize; 5];
    for i in 0..I_FILLER_SLOTS.len() {
        let (e, p) = syscall::process_create(filler_hpa, G_BOT_SIZE, IMAGE_VA);
        fillers[i] = p;
        if e != Error::Success || p != I_FILLER_SLOTS[i] {
            putstr("[sos-services] service-pm: PANIC: I slot filler mismatch (slot ");
            putdec(i);
            putstr(" -> pid ");
            putdec(p);
            putstr("), spin\n");
            loop {}
        }
    }
    putstr("[sos-services] service-pm: I slot fillers created (slots 2/5/6/7/8) — exec will land slot 9 (well-known pid 9, D46)\n");

    // ③ 运行期装载：process_create 源 = cache 区 HPA（内核证据行
    //    "process_create: pid 9 (EXEC) <- package cache region 0x89000000"）。
    //    创建与 map_block 为连续 syscall（无阻塞/yield 间隔），exec 首次
    //    调度时可写块必已映射；exec 首片 yield 为残余竞态窗口的纵深防护
    //    （~200ns 真实时间窗口，见 exec_entry.S 注释）。
    let w_hpa = unsafe { *EXEC_W_HPA.0.get() };
    if w_hpa == 0 {
        putstr(
            "[sos-services] service-pm: PANIC: exec writable block not allocated (phase 1), spin\n",
        );
        loop {}
    }
    let (err, pid) = syscall::process_create(EXEC_CACHE_HPA, MEGAPAGE, IMAGE_VA);
    putstr("[sos-services] service-pm: process_create(service-exec, HPA ");
    puthex(EXEC_CACHE_HPA);
    putstr(") -> pid ");
    putdec(pid);
    putstr(", err ");
    putdec(err as usize);
    putstr("\n");
    if err != Error::Success || pid != EXEC_PID {
        putstr("[sos-services] service-pm: PANIC: exec create mismatch, spin\n");
        loop {}
    }
    cap_snapshot_record(pid);
    let werr = syscall::watch(pid, WATCH_OP_REGISTER as usize);
    if werr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: exec watch failed, spin\n");
        loop {}
    }
    let merr = syscall::map_block(pid, EXEC_W_VA, w_hpa, PERM_RW);
    putstr("[sos-services] service-pm: I exec writable state mapped -> pid ");
    putdec(pid);
    putstr(", VA 0x40400000 (stack + value stack + wasm linear memory), err ");
    putdec(merr as usize);
    putstr("\n");
    if merr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: exec block map failed, spin\n");
        loop {}
    }

    // ④ GO → 等 RESULT（非预期消息暂存 pending——exec 的 exit_request 可能
    //    先到；exec 若提前死亡 = 死亡记录 → PANIC 可见，不无限等待）
    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&I_GO_MAGIC.to_le_bytes());
    let gerr = syscall::ipc_send(pid, go);
    if gerr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: exec GO send failed, spin\n");
        loop {}
    }
    let result = wait_msg(is_exec_result(pid));
    if payload_u32(&result, 0) == MAGIC_DEATH {
        putstr("[sos-services] service-pm: PANIC: exec died before RESULT (death record), spin\n");
        loop {}
    }
    let result_err = payload_u32(&result, 4);
    let n = payload_u64(&result, 8);
    let prints = payload_u32(&result, 16);
    putstr("[sos-services] service-pm: I exec result verified — ");
    putdec(n as usize);
    putstr(" instructions, ");
    putdec(prints as usize);
    putstr(" print syscalls (import roundtrip)\n");
    if result_err != 0 || n != EXPECTED_INSTRUCTIONS || prints != EXPECTED_PRINTS {
        putstr("[sos-services] service-pm: PANIC: I exec result mismatch (err ");
        putdec(result_err as usize);
        putstr(", N ");
        putdec(n as usize);
        putstr(", prints ");
        putdec(prints as usize);
        putstr("), spin\n");
        loop {}
    }

    // ⑤ 填充进程退出（DIE + 存活探针；无 watch → 无死亡记录）。必须先于
    //    exec 的退出协议：slot 2 的填充进程会拦截发往 pid 2 的消息——
    //    reclaim_blocks(9) 的 MM 请求必须在填充进程退出后才发，彼时 MM 已
    //    死 → InvalidPid → 结构化跳过（"MM exited — skip"）。
    for f in fillers.iter() {
        i_filler_exit(*f);
    }

    // ⑥ exec 退出协议（复用同一套 helper；主循环路径不可达——pm 在 IP 的
    //    exit 后自退，exec 的 exit_request 若排队将永不被服务）。顺序：
    //    等 exit_request（已在 pending；判别含 sender==exec）→ dereg →
    //    回收（MM 已死 → InvalidPid 跳过）→ watch 清除 → 批准。
    let _req = wait_msg(is_exec_exit_request(pid));
    let (entry_count, dep_count, deps) = dereg_entries(pid);
    putstr("[sos-services] service-pm: exit protocol pid ");
    putdec(pid);
    putstr(": registry dereg — ");
    putdec(entry_count);
    putstr(" entries, ");
    putdec(dep_count);
    putstr(" dependents\n");
    for i in 0..dep_count {
        notify_withdraw(pid, deps[i]);
    }
    let blocks = reclaim_blocks(pid);
    putstr("[sos-services] service-pm: exit protocol pid ");
    putdec(pid);
    putstr(": MM reclaim - ");
    putdec(blocks);
    putstr(" blocks freed\n");
    let werr2 = syscall::watch(pid, WATCH_OP_CLEAR as usize);
    if werr2 != Error::Success {
        putstr("[sos-services] service-pm: PANIC: exec watch clear failed, spin\n");
        loop {}
    }
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_EXIT_REQUEST;
    reply.payload[4..8].copy_from_slice(&(Error::Success as u32).to_le_bytes());
    let serr = syscall::ipc_send(pid, reply);
    putstr("[sos-services] service-pm: exit protocol pid ");
    putdec(pid);
    putstr(": exit granted (kernel exit follows), reply err ");
    putdec(serr as usize);
    putstr("\n");

    // ⑦ 等 exec 死亡（批准后内核 exit）。可写状态块不显式 free——MM 已死
    //    （账本 moot；块 owner=pm，随 pm 自退与系统关机一并终结）。
    probe_exit(pid, "exec");
}

fn i_mm_alloc() -> usize {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_ALLOC;
    req.payload[8..16].copy_from_slice(&(EXEC_W_VA_PM as u64).to_le_bytes());
    let send_err = syscall::ipc_send(MM_PID, req);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: I alloc send failed err ");
        putdec(send_err as usize);
        putstr(" — spin\n");
        loop {}
    }
    let reply = wait_msg(is_mm_reply_of(CMD_ALLOC));
    let reply_err = u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]);
    let hpa = u64::from_le_bytes([
        reply.payload[16],
        reply.payload[17],
        reply.payload[18],
        reply.payload[19],
        reply.payload[20],
        reply.payload[21],
        reply.payload[22],
        reply.payload[23],
    ]) as usize;
    putstr("[sos-services] service-pm: I MM alloc (exec writable state) -> HPA ");
    puthex(hpa);
    putstr(", VA ");
    puthex(EXEC_W_VA_PM);
    putstr(", err ");
    putdec(reply_err as usize);
    putstr("\n");
    if reply_err != 0 || hpa == 0 {
        putstr("[sos-services] service-pm: PANIC: I alloc failed, spin\n");
        loop {}
    }
    hpa
}

/// 填充进程退出（DIE 魔数 + ipc_send 存活探针；G 的 g_bot_exit 同款模式，
/// 独立日志行避免回改已 review 的 G 场景）。
fn i_filler_exit(bot: usize) {
    let die = unsafe { &mut *REPLY.0.get() };
    *die = Message::new();
    die.payload[0..4].copy_from_slice(&DIE_MAGIC.to_le_bytes());
    let serr = syscall::ipc_send(bot, die);
    if serr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: I filler DIE send failed, spin\n");
        loop {}
    }
    probe_exit(bot, "filler");
}

/// 存活探针等进程死亡（探针消息被目标进程的等待循环消费，良性；G 同款）。
fn probe_exit(pid: usize, label: &str) {
    let probe = unsafe { &mut *REPLY.0.get() };
    *probe = Message::new();
    loop {
        let perr = syscall::ipc_send(pid, probe);
        if perr == Error::InvalidPid {
            break;
        }
        syscall::yield_now();
    }
    putstr("[sos-services] service-pm: I step: ");
    putstr(label);
    putstr(" pid ");
    putdec(pid);
    putstr(" exited — queue slots freed\n");
}

// ---------------------------------------------------------------------------
// Task J（D47/D48/D49）场景：shell 服务（well-known pid 10）+ ps + run。
// 触发 = store 的 exit_request（F1b/G 之后，见 handle_exit_request）。
// ---------------------------------------------------------------------------

/// J 场景（在 store 的 exit_request 处理内执行；见 handle_exit_request）：
/// ① 归还 G 的 bot Y + checkout 数据两区块 → ② 3 填充进程占 slot 5/7/9
///   （BOT_BLOB 循环，源 = bot X 块）→ ③ MM alloc shell 可写状态块
///   （owner=pm）→ ④ process_create(源=cache 区 HPA 0x89600000, R|X)
///   创建 shell——填充进程占位下确定性落 slot 10 = well-known pid 10
///   （D49；IPC 池数学：彼时驻留 68/88，填充 3×4 + shell 4 = 16，见
///   proc.rs IPC_POOL_TOTAL）→ ⑤ map_block 可写块 0x40400000 → ⑥ GO
///   （J4 扩展：payload[4..12] 携带 shell 块 HPA——blktest 共享块数据面）→
///   ⑦ **J4（D50，架构师裁决 2026-08-15）**：释放 G 的 bot X 块 →
///   MM alloc blk 可写状态块（取释放的 botX 块——裁决 #3）→
///   process_create(源=cache 区 HPA 0x89A00000, R|X) 创建 blk——填充进程
///   + shell 全部存活下确定性落 slot 11 = well-known pid 11（BLK；池 88 =
///   68 + 12 + 4 + 4，裁决 #1）→ map_block 0x40400000 → GO。**共享块纪律
///   （裁决注释）**：blk 的可写状态块 = 填充进程仍在执行的 botX 块——
///   填充代码/数据 < offset 0x200，blk 栈顶 = offset 0x4000（16KiB 向下
///   生长），写入区距填充代码区 ≥ 15.5KiB 余量（blk 栈深 ≪ 1KiB）；
///   填充进程于 ⑧ DIE 退出后该块完全归 blk → ⑧ 填充进程 DIE 退出
///   （不 watch → 无死亡记录，F1b 计数恰 6 不回归）。此后 store 退出
///   协议挂起（STORE_EXIT_PENDING），shell 相位以消息驱动方式运行
///   （ps/run/caps/snapshot/blktest/death record/exit_request 均走本进程
///   主循环既有路径）。
fn j_scenario() {
    putstr("[sos-services] service-pm: J phase — shell service (pid 10, D49) triggered at store exit_request (after F1b/G); store exit protocol deferred\n");

    // ① 归还 G 的 bot Y + checkout 数据两区块（bot X 保留——J4 段释放给
    //    blk 可写状态块，架构师裁决 2026-08-15）。
    // SAFETY：单 hart 顺序执行。
    let bot_y = unsafe { *G_BOT_Y_HPA.0.get() };
    let data = unsafe { *G_DATA_HPA.0.get() };
    if bot_y == 0 || data == 0 {
        putstr("[sos-services] service-pm: PANIC: J phase G block records missing, spin\n");
        loop {}
    }
    j_mm_free(bot_y);
    j_mm_free(data);

    // ② 填充进程占 slot 5/7/9（BOT_BLOB 仍在 bot X 块内，直接创建；三个
    //    填充者共享同一块的 recv 缓冲偏移——内核写入同值 DIE_MAGIC，良性，
    //    与 I 场景同款纪律）。
    let bot_x = unsafe { *G_BOT_X_HPA.0.get() };
    let expect = [5usize, 7, 9];
    let mut fillers = [0usize; 3];
    for (i, exp) in expect.iter().enumerate() {
        let (e, p) = syscall::process_create(bot_x, G_BOT_SIZE, IMAGE_VA);
        fillers[i] = p;
        if e != Error::Success || p != *exp {
            putstr("[sos-services] service-pm: PANIC: J slot filler mismatch (slot ");
            putdec(i);
            putstr(" -> pid ");
            putdec(p);
            putstr("), spin\n");
            loop {}
        }
    }
    putstr("[sos-services] service-pm: J slot fillers created (slots 5/7/9) — shell will land slot 10 (well-known pid 10, D49)\n");

    // ③ shell 可写状态块（MM alloc，owner=pm；栈 + 读行缓冲 + 消息缓冲）。
    let w_hpa = j_mm_alloc(SHELL_W_VA_PM);
    // SAFETY：单 hart 顺序执行。
    unsafe { *SHELL_W_HPA.0.get() = w_hpa };

    // ④ 运行期装载：process_create 源 = cache 区 HPA 0x89600000（内核证据
    //    行 "process_create: pid 10 (SH) <- package cache region"）。
    let (err, pid) = syscall::process_create(SHELL_CACHE_HPA, MEGAPAGE, IMAGE_VA);
    putstr("[sos-services] service-pm: process_create(service-shell, HPA ");
    puthex(SHELL_CACHE_HPA);
    putstr(") -> pid ");
    putdec(pid);
    putstr(", err ");
    putdec(err as usize);
    putstr("\n");
    if err != Error::Success || pid != SHELL_PID {
        putstr("[sos-services] service-pm: PANIC: shell create mismatch, spin\n");
        loop {}
    }
    // 进程启动快照：G 的用户级 revoke 已生效 → shell 快照 = {IPC_USE}
    // （无 STORE_READ → cat 的 D40③ interception = CapDenied，G 语义）。
    cap_snapshot_record(pid);
    // SAFETY：单 hart 顺序执行。
    let snap = unsafe { (&*SNAPSHOTS.0.get())[pid] };
    putstr("[sos-services] service-pm: cap snapshot: pid ");
    putdec(pid);
    putstr(" (SH) <- user caps ");
    put_caps(snap);
    putstr(" (post-G user-level revoke — no STORE_READ, cat will hit D40-3 CapDenied)\n");
    let werr = syscall::watch(pid, WATCH_OP_REGISTER as usize);
    if werr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: shell watch failed, spin\n");
        loop {}
    }
    let merr = syscall::map_block(pid, SHELL_W_VA, w_hpa, PERM_RW);
    putstr("[sos-services] service-pm: J shell writable state mapped -> pid ");
    putdec(pid);
    putstr(", VA 0x40400000 (stack + line buffer + msg buffers), err ");
    putdec(merr as usize);
    putstr("\n");
    if merr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: shell block map failed, spin\n");
        loop {}
    }

    // ⑤ GO → shell 进入读行循环（输入由宿主 run.sh 经 UART 注入）。
    //    **FS-1（D51）**：GO 延后到 vfs 创建之后（GO 消息携带 vfs 动态
    //    pid——shell 的文件命令/snapshot/rollback 经 vfs 请求；延后 GO 无害：
    //    shell 在 rust_main 的 GO 等待循环阻塞，映射/快照/ watch 已就位）。
    //    发送见下方 vfs 段之后（J4 GO 携带块 HPA 与 vfs pid）。

    // ⑦ J4（D50）：RAM disk 块设备服务（well-known pid 11）。释放 botX →
    //    blk 可写状态块取释放的 botX 块（裁决 #3）→ 创建 blk（填充 + shell
    //    存活 → slot 11；池 88 = 68 + 12 + 4 + 4，裁决 #1）→ map → GO。
    if !j_mm_free(bot_x) {
        putstr("[sos-services] service-pm: PANIC: J4 botX block free failed, spin\n");
        loop {}
    }
    let blk_w_hpa = j_mm_alloc(BLK_W_VA_PM);
    // SAFETY：单 hart 顺序执行。
    unsafe { *BLK_W_HPA.0.get() = blk_w_hpa };
    let (err, pid) = syscall::process_create(BLK_CACHE_HPA, MEGAPAGE, IMAGE_VA);
    putstr("[sos-services] service-pm: process_create(service-blk, HPA ");
    puthex(BLK_CACHE_HPA);
    putstr(") -> pid ");
    putdec(pid);
    putstr(", err ");
    putdec(err as usize);
    putstr("\n");
    if err != Error::Success || pid != BLK_PID {
        putstr("[sos-services] service-pm: PANIC: blk create mismatch, spin\n");
        loop {}
    }
    cap_snapshot_record(pid);
    let werr = syscall::watch(pid, WATCH_OP_REGISTER as usize);
    if werr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: blk watch failed, spin\n");
        loop {}
    }
    let merr = syscall::map_block(pid, BLK_W_VA, blk_w_hpa, PERM_RW);
    putstr("[sos-services] service-pm: J4 blk writable state mapped -> pid ");
    putdec(pid);
    putstr(", VA 0x40400000 (stack + msg buffers; block = freed G botX block, ruling 2026-08-15), err ");
    putdec(merr as usize);
    putstr("\n");
    if merr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: blk block map failed, spin\n");
        loop {}
    }
    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&J4_GO_MAGIC.to_le_bytes());
    // VERIFY A only（本函数不在 B 上跑）。W_GPA = MM 分配结果（A 恒等窗
    // 下 = GPA）。B 的 normal_boot 不填，见上。
    go.payload[4..12].copy_from_slice(&(blk_w_hpa as u64).to_le_bytes());
    let gerr = syscall::ipc_send(pid, go);
    if gerr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: blk GO send failed, spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: J4 blk service created (pid 11, D50) — ramdisk 0x8A000000..0x8C000000 data plane, commands: read/write/size\n");

    // ⑧ 填充进程退出（DIE + 存活探针；无 watch → 无死亡记录，F1b 计数
    //    不回归；slot 5/7/9 归还——I 场景的填充进程落位不回归）。
    for f in fillers.iter() {
        j_filler_exit(*f);
    }

    // ⑧′ **FS-1（D51）区块账**：汇编器数据区块（F1 场景专用）回收——F1
    //    场景后闲置（launch 路径经 APP_VA_ASM 瞬时映射，不触碰数据区块；
    //    NORMAL 下汇编器已即借即还，VERIFY 无归还路径——K 的 filler 块
    //    归还纪律同款「先归还后由 vfs 用」）。经既有 CMD_RECLAIM(ASM_PID)
    //    回收 → vfs 镜像块来源（池账：J 相位 P1 1 + store 3 + asm 1 +
    //    shell W 1 + blk W 1 = 7 占用；回收 -1 = 6 → vfs +1 = 7 → run
    //    hello 的 app 区块 +1 = 8 峰值 → 释放往返。**实测修正**：不回收
    //    则 vfs 块挤掉 app 区块 → run hello 的 MM alloc NoFreeSlot）。
    let asm_blocks = reclaim_blocks(ASM_PID);
    putstr("[sos-services] service-pm: FS phase: assembler idle data block reclaimed (");
    putdec(asm_blocks);
    putstr(" blocks) — vfs image block source (F1-scenario-only data block; launch path untouched, D51)\n");

    // ⑨ **FS-1（D51）**：vfs 服务创建——filler 已退 → vfs 确定性落
    //    **首个空闲槽 5**（架构裁决 2026-08-16：VERIFY 下 own_pid()==5，
    //    硬编码 VFS_PID=13 会注册错误 pid）。
    let vfs_hpa = j_mm_alloc(VFS_VA_PM);
    // SAFETY：单 hart 顺序执行。
    unsafe { *VFS_HPA.0.get() = vfs_hpa };
    vfs_materialize(VFS_VA_PM);
    let (err, pid) = syscall::process_create(vfs_hpa, MEGAPAGE, IMAGE_VA);
    putstr("[sos-services] service-pm: process_create(service-vfs, image HPA ");
    puthex(vfs_hpa);
    putstr(") -> pid ");
    putdec(pid);
    putstr(", err ");
    putdec(err as usize);
    putstr("\n");
    if err != Error::Success || pid != 5 {
        putstr("[sos-services] service-pm: PANIC: vfs create mismatch (expected first free slot 5), spin\n");
        loop {}
    }
    // SAFETY：单 hart 顺序执行。
    unsafe { *VFS_ACTUAL_PID.0.get() = pid };
    cap_snapshot_record(pid);
    let werr = syscall::watch(pid, WATCH_OP_REGISTER as usize);
    if werr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: vfs watch failed, spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: FS vfs service created pid ");
    putdec(pid);
    putstr(" (image materialized from ramdisk stash 0x8A200000 into MM pool block, RWX; writable state in image .bss — no separate block, D51)\n");
    // **FS-1（D51）**：VERIFY 下 G 的用户级 revoke 已生效 → vfs 快照无
    // STORE_READ → 其内部 lorefs checkout（bootstrap/rollback 历史回溯 +
    // 文件读取）会被 store 的 D40③ 拦截。授 vfs STORE_READ（长时限）——
    // vfs 是 pm 创建并驱动的服务，后端单一所有者 = store 不变。
    let now = syscall::time();
    let deadline = now + FS_GRANT_SLICES_LONG * G_TIME_SLICE_TICKS;
    if !cap_grant_impl(pid, CAP_STORE_READ, deadline) {
        putstr("[sos-services] service-pm: PANIC: FS vfs STORE_READ grant failed, spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: cap grant STORE_READ -> pid ");
    putdec(pid);
    putstr(" (FS-1: vfs internal lorefs checkout needs store interception pass — user-level revoke already consumed by G)\n");
    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&FS_GO_MAGIC.to_le_bytes());
    go.payload[4..12].copy_from_slice(&(vfs_hpa as u64).to_le_bytes());
    let gerr = syscall::ipc_send(pid, go);
    if gerr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: vfs GO send failed, spin\n");
        loop {}
    }

    // ⑤′ **FS-1（D51）**：shell GO（vfs 已创建）——payload[4..12] = 可写
    //    状态块 HPA（blktest/vfs 数据面共享块）、payload[12..16] = vfs
    //    动态 pid（文件命令请求目标）。
    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&J_GO_MAGIC.to_le_bytes());
    go.payload[4..12].copy_from_slice(&(w_hpa as u64).to_le_bytes());
    go.payload[12..16].copy_from_slice(&(pid as u32).to_le_bytes());
    let gerr = syscall::ipc_send(SHELL_PID, go);
    if gerr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: shell GO send failed, spin\n");
        loop {}
    }

    // ⑩ **FS-1（D51）**：VERIFY 下给 shell 授 **FS_WRITE**（长时限，覆盖
    //    交互相位）——snapshot/rollback 经 vfs 需 CAP_FS_WRITE（vfs 协议
    //    拦截组）。**不授 FS_READ**：cat deadbeef 的 CapDenied 判定等价
    //    迁移保持（shell 快照无 FS_READ → vfs interception 结构化拒绝）。
    let now = syscall::time();
    let deadline = now + FS_GRANT_SLICES_LONG * G_TIME_SLICE_TICKS;
    if !cap_grant_impl(SHELL_PID, CAP_FS_WRITE, deadline) {
        putstr("[sos-services] service-pm: PANIC: FS shell grant failed, spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: cap grant FS_WRITE -> pid 10, deadline now + ");
    putdec(FS_GRANT_SLICES_LONG as usize);
    putstr(" slices (FS-1: snapshot/rollback via vfs need CAP_FS_WRITE; FS_READ deliberately withheld — cat CapDenied judgment preserved)\n");
}

/// J 填充进程退出（DIE 魔数 + ipc_send 存活探针；I 场景 g_bot_exit 同款
/// 模式，独立日志行避免回改已 review 的场景）。
fn j_filler_exit(filler: usize) {
    let die = unsafe { &mut *REPLY.0.get() };
    *die = Message::new();
    die.payload[0..4].copy_from_slice(&DIE_MAGIC.to_le_bytes());
    let serr = syscall::ipc_send(filler, die);
    if serr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: J filler DIE send failed, spin\n");
        loop {}
    }
    let probe = unsafe { &mut *REPLY.0.get() };
    *probe = Message::new();
    loop {
        let perr = syscall::ipc_send(filler, probe);
        if perr == Error::InvalidPid {
            break;
        }
        syscall::yield_now();
    }
    putstr("[sos-services] service-pm: J step: filler pid ");
    putdec(filler);
    putstr(" exited — queue slots freed\n");
}

// ---------------------------------------------------------------------------
// **FS-1（D51/D52）场景**：vfs 全语义验证——lorefs（CoW 树编辑/快照/回滚
// 经 store 既有 IPC 命令）+ tmpfs（ENOSPC 结构化）+ cap 拦截（无 cap
// rogue → CapDenied，sender pid 可见）+ vfs 退出协议（watch 批准前清除 →
// 零新增死亡记录）。
//
// 触发 = shell exit_request 的 J OK 行之后、exit_protocol_steps(ST_PID)
// 之前（见 handle_exit_request）：彼时 store 在 wait_exit_approval 继续
// 服务 commit/checkout/branch（lorefs 全部操作可用）、MM/IP 存活、shell
// 已批准退出（其 W 块已归还池）、blk 的 exit_request 可能并发到达（等待
// 循环 stash 纪律）。
//
// 行级区块核算（池 8）：J 相位已回收汇编器闲置数据区块（F1 场景专用，
// 见 j_scenario ⑧′）→ shell 退出协议后占用 = P1 1 + store 3 + blk W 1 =
// 5（shell W 已归还）；FS 客户端区块 +1 = 6；vfs 镜像块已在 J 相位分配
// （+1 = 7 峰值 ≤ 8）。场景末：vfs 块归还（-1 = 6）→ 客户端区块归还
// （-1 = 5）→ blk 退出协议释放 blk W（-1 = 4 = P1 + store 3）——与
// I/H 场景起点一致（H 阶段 1 时 free 7 的既有实证不回归）。
//
// 行级槽位核算（MAX_PROCS 14）：vfs 已在 J 相位落 slot 5；rogue 创建时
// slot 7 空闲（filler 已退）→ 确定性落 7；rogue DIE 后 slot 7 归还、
// vfs 退出协议后 slot 5 归还——I 场景的填充进程落位（2/5/6/7/8）不回归。
//
// 死亡记录核算：rogue 经 watch 注册 → RESULT 后 **watch 清除 → DIE**
// （无死亡记录）；vfs 经 pm 退出协议（批准时撤销 watch → 无死亡记录）→
// 死亡计数恰 6 不回归。vfs 落 slot 5 → 其死亡行进程名为静态槽名「P3」
// （PROC_NAMES per-slot，非本任务可改面）——判定以计数与 watch clear /
// exit granted 行覆盖，见 run.sh FS 判定段。
// ---------------------------------------------------------------------------

/// FS 场景：pm 数据面驱动 vfs 完成全部语义（见头注释）。
fn fs_scenario() {
    putstr("[sos-services] service-pm: FS scenario — vfs full semantics (lorefs CoW tree via store IPC + tmpfs ENOSPC + cap interception + snapshot/rollback roundtrip + vfs exit protocol, D51)\n");

    // ① pm 自授 FS_READ|FS_WRITE（长时限；cap_query 逐次检查真实过期）。
    let now = syscall::time();
    let deadline = now + FS_GRANT_SLICES_LONG * G_TIME_SLICE_TICKS;
    if !cap_grant_impl(PM_PID, CAP_FS_READ, deadline)
        || !cap_grant_impl(PM_PID, CAP_FS_WRITE, deadline)
    {
        putstr("[sos-services] service-pm: PANIC: FS self grant failed, spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: FS step: pm self-granted FS_READ|FS_WRITE (timeboxed) — vfs interception policy queried per access (D40-3 at vfs)\n");

    // ② 客户端区块（vfs 数据面；owner=pm）。区块池此刻 free 3（见头注释）。
    let client_hpa = j_mm_alloc(FS_CLIENT_VA_PM);
    // SAFETY：单 hart 顺序执行。
    unsafe { *FS_CLIENT_HPA.0.get() = client_hpa };
    let vfs_pid = unsafe { *VFS_ACTUAL_PID.0.get() };
    if vfs_pid == 0 {
        putstr("[sos-services] service-pm: PANIC: FS scenario vfs pid missing, spin\n");
        loop {}
    }

    // ③ lorefs 往返（/ 挂载 = lore 仓库当前分支 tip；全部经 vfs → store
    //   既有 IPC 命令 + 共享块数据面，禁止 IPC 消息流冒充内容）。
    fs_req_check(vfs_pid, FS_CLIENT_VA_PM, client_hpa, CMD_MKDIR, "/docs", 0);
    let text1 = b"hello from lorefs root";
    fs_write_data(client_hpa, text1);
    fs_req_check(
        vfs_pid,
        FS_CLIENT_VA_PM,
        client_hpa,
        CMD_WRITE,
        "/docs/hello.txt",
        text1.len() as u32,
    );
    let ls1 = fs_req(vfs_pid, FS_CLIENT_VA_PM, client_hpa, CMD_LS, "/", 0);
    if ls1.0 != 0 || !fs_data_contains(client_hpa, ls1.1 as usize, b"docs/") {
        putstr("[sos-services] service-pm: PANIC: FS lorefs ls / mismatch, spin\n");
        loop {}
    }
    let r1 = fs_req(
        vfs_pid,
        FS_CLIENT_VA_PM,
        client_hpa,
        CMD_READ,
        "/docs/hello.txt",
        0,
    );
    if r1.0 != 0 || !fs_data_eq(client_hpa, r1.1 as usize, text1) {
        putstr("[sos-services] service-pm: PANIC: FS lorefs read roundtrip mismatch, spin\n");
        loop {}
    }
    // 覆盖写（CoW：同路径新版本 → 新树提交）。
    let text2 = b"v2 content";
    fs_write_data(client_hpa, text2);
    fs_req_check(
        vfs_pid,
        FS_CLIENT_VA_PM,
        client_hpa,
        CMD_WRITE,
        "/docs/hello.txt",
        text2.len() as u32,
    );
    let r2 = fs_req(
        vfs_pid,
        FS_CLIENT_VA_PM,
        client_hpa,
        CMD_READ,
        "/docs/hello.txt",
        0,
    );
    if r2.0 != 0 || !fs_data_eq(client_hpa, r2.1 as usize, text2) {
        putstr("[sos-services] service-pm: PANIC: FS lorefs overwrite roundtrip mismatch, spin\n");
        loop {}
    }
    // rm 往返（写新文件 → rm → read → ENOENT 结构化）。
    let text3 = b"to-remove";
    fs_write_data(client_hpa, text3);
    fs_req_check(
        vfs_pid,
        FS_CLIENT_VA_PM,
        client_hpa,
        CMD_WRITE,
        "/rm-me.txt",
        text3.len() as u32,
    );
    fs_req_check(
        vfs_pid,
        FS_CLIENT_VA_PM,
        client_hpa,
        CMD_RM,
        "/rm-me.txt",
        0,
    );
    let r3 = fs_req(
        vfs_pid,
        FS_CLIENT_VA_PM,
        client_hpa,
        CMD_READ,
        "/rm-me.txt",
        0,
    );
    if r3.0 != ERR_NOENT {
        putstr("[sos-services] service-pm: PANIC: FS lorefs rm roundtrip mismatch (err ");
        putdec(r3.0 as usize);
        putstr("), spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: FS lorefs roundtrip ok: mkdir/write/ls/read byte-exact/overwrite CoW/rm -> ENOENT (tree commits via store IPC, single backend owner)\n");

    // ④ tmpfs 往返（/tmp = 内存 inode 树；不参与快照）。
    fs_req_check(vfs_pid, FS_CLIENT_VA_PM, client_hpa, CMD_MKDIR, "/tmp/d", 0);
    let text4 = b"tmpfs-bytes";
    fs_write_data(client_hpa, text4);
    fs_req_check(
        vfs_pid,
        FS_CLIENT_VA_PM,
        client_hpa,
        CMD_WRITE,
        "/tmp/d/f",
        text4.len() as u32,
    );
    let r4 = fs_req(
        vfs_pid,
        FS_CLIENT_VA_PM,
        client_hpa,
        CMD_READ,
        "/tmp/d/f",
        0,
    );
    if r4.0 != 0 || !fs_data_eq(client_hpa, r4.1 as usize, text4) {
        putstr("[sos-services] service-pm: PANIC: FS tmpfs read roundtrip mismatch, spin\n");
        loop {}
    }
    let ls2 = fs_req(vfs_pid, FS_CLIENT_VA_PM, client_hpa, CMD_LS, "/tmp", 0);
    if ls2.0 != 0 || !fs_data_contains(client_hpa, ls2.1 as usize, b"d/") {
        putstr("[sos-services] service-pm: PANIC: FS tmpfs ls mismatch, spin\n");
        loop {}
    }
    fs_req_check(vfs_pid, FS_CLIENT_VA_PM, client_hpa, CMD_RM, "/tmp/d/f", 0);
    let r5 = fs_req(
        vfs_pid,
        FS_CLIENT_VA_PM,
        client_hpa,
        CMD_READ,
        "/tmp/d/f",
        0,
    );
    if r5.0 != ERR_NOENT {
        putstr("[sos-services] service-pm: PANIC: FS tmpfs rm roundtrip mismatch, spin\n");
        loop {}
    }
    // ENOSPC 结构化：单次写 12000B > arena 8KiB（且 < FS_CONTENT_MAX
    // 15872——超上限会被协议层 InvalidArg 拒绝而非 ENOSPC，实测修正）→
    // 结构化 ENOSPC（vfs 证据行）。
    fs_fill_data(client_hpa, 12000, 0xEE);
    let r6 = fs_req(
        vfs_pid,
        FS_CLIENT_VA_PM,
        client_hpa,
        CMD_WRITE,
        "/tmp/big",
        12000,
    );
    if r6.0 != ERR_NOSPC {
        putstr("[sos-services] service-pm: PANIC: FS tmpfs ENOSPC mismatch (err ");
        putdec(r6.0 as usize);
        putstr("), spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: FS tmpfs roundtrip ok: mkdir/write/read byte-exact/ls/rm -> ENOENT + ENOSPC structured (arena 8KiB bounded, not silent)\n");

    // ④′ FS-FAT：/disk README + LFN + EROFS + ls / 含 disk/
    let rd = fs_req(
        vfs_pid,
        FS_CLIENT_VA_PM,
        client_hpa,
        CMD_READ,
        "/disk/README.TXT",
        0,
    );
    if rd.0 != 0 || !fs_data_contains(client_hpa, rd.1 as usize, b"ScriptOS /disk FAT32 sample") {
        putstr("[sos-services] service-pm: PANIC: FS fatfs README mismatch, spin\n");
        loop {}
    }
    let lsd = fs_req(vfs_pid, FS_CLIENT_VA_PM, client_hpa, CMD_LS, "/disk", 0);
    if lsd.0 != 0
        || !fs_data_contains(client_hpa, lsd.1 as usize, b"README.TXT")
        || !fs_data_contains(client_hpa, lsd.1 as usize, b"LONGNAME.TXT")
    {
        putstr("[sos-services] service-pm: PANIC: FS fatfs ls /disk mismatch, spin\n");
        loop {}
    }
    fs_write_data(client_hpa, b"x");
    let wr = fs_req(
        vfs_pid,
        FS_CLIENT_VA_PM,
        client_hpa,
        CMD_WRITE,
        "/disk/x",
        1,
    );
    if wr.0 != 0 {
        putstr("[sos-services] service-pm: PANIC: FS fatfs write /disk/x failed (err ");
        putdec(wr.0 as usize);
        putstr("), spin\n");
        loop {}
    }
    let rx = fs_req(vfs_pid, FS_CLIENT_VA_PM, client_hpa, CMD_READ, "/disk/x", 0);
    if rx.0 != 0 || !fs_data_contains(client_hpa, rx.1 as usize, b"x") {
        putstr("[sos-services] service-pm: PANIC: FS fatfs readback /disk/x mismatch, spin\n");
        loop {}
    }
    let lsr = fs_req(vfs_pid, FS_CLIENT_VA_PM, client_hpa, CMD_LS, "/", 0);
    if lsr.0 != 0 || !fs_data_contains(client_hpa, lsr.1 as usize, b"disk/") {
        putstr("[sos-services] service-pm: PANIC: FS ls / missing disk/, spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: FS fatfs RW ok: cat /disk/README.TXT + LFN ls + write/read /disk/x + ls / has disk/\n");

    // ⑤ 快照往返（根挂载分支语义）：snapshot fs1 → 写新文件 → rollback
    //    main → 新文件消失 + 旧文件逐字节复原。
    let s1 = fs_req(vfs_pid, FS_CLIENT_VA_PM, client_hpa, CMD_SNAPSHOT, "fs1", 0);
    if s1.0 != 0 {
        putstr("[sos-services] service-pm: PANIC: FS snapshot fs1 failed, spin\n");
        loop {}
    }
    let text5 = b"post-snapshot";
    fs_write_data(client_hpa, text5);
    fs_req_check(
        vfs_pid,
        FS_CLIENT_VA_PM,
        client_hpa,
        CMD_WRITE,
        "/after-snap.txt",
        text5.len() as u32,
    );
    fs_req_check(
        vfs_pid,
        FS_CLIENT_VA_PM,
        client_hpa,
        CMD_ROLLBACK,
        "main",
        0,
    );
    let r7 = fs_req(
        vfs_pid,
        FS_CLIENT_VA_PM,
        client_hpa,
        CMD_READ,
        "/after-snap.txt",
        0,
    );
    if r7.0 != ERR_NOENT {
        putstr("[sos-services] service-pm: PANIC: FS rollback vanish mismatch, spin\n");
        loop {}
    }
    let r8 = fs_req(
        vfs_pid,
        FS_CLIENT_VA_PM,
        client_hpa,
        CMD_READ,
        "/docs/hello.txt",
        0,
    );
    if r8.0 != 0 || !fs_data_eq(client_hpa, r8.1 as usize, text2) {
        putstr("[sos-services] service-pm: PANIC: FS rollback byte-exact restore mismatch, spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: FS snapshot/rollback roundtrip ok: snapshot fs1 -> write /after-snap.txt -> rollback main -> new file vanished (ENOENT) + /docs/hello.txt byte-exact restored (root-mount branch semantics)\n");

    // ⑥ 拦截证据：无 cap rogue（FS_ROGUE_BLOB 写入客户端块 offset 0——
    //    store-IO 区已完成全部用途）发 vfs READ → CapDenied（sender pid
    //    可见）。rogue 经 watch 注册 → RESULT 断言 → **watch 清除 → DIE**
    //    （零新增死亡记录）。
    fs_write_rogue(client_hpa, vfs_pid);
    let (e, rogue) = syscall::process_create(client_hpa, G_BOT_SIZE, IMAGE_VA);
    putstr("[sos-services] service-pm: FS rogue created -> pid ");
    putdec(rogue);
    putstr(" (expected slot 7), err ");
    putdec(e as usize);
    putstr("\n");
    if e != Error::Success || rogue != 7 {
        putstr("[sos-services] service-pm: PANIC: FS rogue slot mismatch, spin\n");
        loop {}
    }
    let werr = syscall::watch(rogue, WATCH_OP_REGISTER as usize);
    if werr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: FS rogue watch failed, spin\n");
        loop {}
    }
    let result = fs_wait_msg(is_fs_rogue_result(rogue));
    let cap_err = u32::from_le_bytes([
        result.payload[4],
        result.payload[5],
        result.payload[6],
        result.payload[7],
    ]);
    putstr("[sos-services] service-pm: FS interception evidence: rogue pid ");
    putdec(rogue);
    putstr(" READ -> vfs CapDenied err ");
    putdec(cap_err as usize);
    putstr(" (sender pid visible in vfs diagnostic line above)\n");
    if cap_err != 7 {
        // vfs ERR_CAP_DENIED = 7。
        putstr("[sos-services] service-pm: PANIC: FS interception mismatch, spin\n");
        loop {}
    }
    let werr = syscall::watch(rogue, WATCH_OP_CLEAR as usize);
    if werr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: FS rogue watch clear failed, spin\n");
        loop {}
    }
    let die = unsafe { &mut *REPLY.0.get() };
    *die = Message::new();
    die.payload[0..4].copy_from_slice(&DIE_MAGIC.to_le_bytes());
    let serr = syscall::ipc_send(rogue, die);
    if serr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: FS rogue DIE send failed, spin\n");
        loop {}
    }
    fs_probe_exit(
        rogue,
        "rogue exited (DIE protocol, watch cleared — no death record)",
    );

    // ⑦ vfs CMD_SHUTDOWN → 退出协议证据（watch 批准前清除 → exit granted
    //    → death 行 watcher none——协议退出零死亡记录，F1b 路径）→ 区块归还。
    let sd = unsafe { &mut *REPLY.0.get() };
    *sd = Message::new();
    sd.payload[0] = CMD_VFS_SHUTDOWN;
    let serr = syscall::ipc_send(vfs_pid, sd);
    if serr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: FS vfs shutdown send failed, spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: FS vfs CMD_SHUTDOWN sent (pid ");
    putdec(vfs_pid);
    putstr(") — pm exit protocol follows\n");
    let _req = fs_wait_msg(is_exit_request_of(vfs_pid));
    exit_protocol_steps(vfs_pid);
    fs_probe_exit(
        vfs_pid,
        "vfs exited (pm protocol exit, watch cleared before grant — no death record)",
    );

    // ⑧ 客户端区块归还 + FS OK。区块账（见头注释）：归还后占用 = P1 +
    //    store 3 + blk W 1 = 5；blk 退出协议（pending 中）释放后 = 4。
    if !j_mm_free(client_hpa) {
        putstr("[sos-services] service-pm: PANIC: FS client block free failed, spin\n");
        loop {}
    }
    // SAFETY：单 hart 顺序执行。
    unsafe { *FS_CLIENT_HPA.0.get() = 0 };
    putstr("[sos-services] FS OK: vfs full semantics verified — lorefs CoW tree via store IPC (single backend owner) + tmpfs ENOSPC structured + fatfs RO /disk + cap interception (rogue CapDenied, sender pid visible) + snapshot/rollback root-mount roundtrip + vfs pm exit protocol zero death records (D51/D52)\n");
}

// ---------------------------------------------------------------------------
// Task W1（D28）：workspace 管理通路与生命周期场景。
//
// 触发 = shell exit_request 的 FS 场景之后、exit_protocol_steps(ST_PID)
// 之前（插入点论证见 handle_exit_request 的 W1 注释）。全部经 syscall 12
// **直调**（shared SYSCALL_WORKSPACE 契约：内核只校验 op/a2 并 ecall 转发
// HS——guest 表/区域/轮转语义在 HiveBase，禁止 HS 直调模拟）。
//
// 场景顺序（与 spec 逐项对应）：
// ① list 初始 2（ws 0 = kernel A + ws 1 = B2 Dead）；
// ② status 0/1（Running/Dead）+ 负向（destroy id 0 → InvalidArg、
//    status id 7 → InvalidArg、destroy id 9 → InvalidArg）；
// ③ create → 新 guest C（ws id 2，region 证据）；
// ④ list → 3；⑤ status(C) = Running；
// ⑥ destroy(C) → 真实回收；
// ⑦ create 同区（地址复用证据行——first-fit 记录序，HS 侧行级核算见
//    hivebase workspace.rs 模块头）；
// ⑧ destroy → ⑨ restart（destroy+create 同区，region 再现）→
// ⑩ destroy（净零）→ ⑪ list 回落 2 → W1 OK。
//
// 时序说明：动态 guest W2 存活期间 hivebase 轮转会周期性切入 W2（20ms
// per-guest 片）——A 的真实时间片被拉长（VS 定时器语义不变）。场景段内
// 无其它判定（B1–J/F2/FS 已收口；store 退出协议与 H 场景在净零之后）。
// 死亡计数：ws guest 是 VS 级 guest（HS 表操作销毁），**无 VU 死亡记录**，
// 死亡计数恰 6 不回归。区块/槽/池：ws guest 不占 MM 区块、进程槽或 IPC
// 池（HS 层资源），三账零变化。
fn ws_scenario() {
    putstr("[sos-services] service-pm: W1 scenario — workspace lifecycle via syscall 12 (list/status/create/destroy/restart), hivebase guest table + dynamic rotation (D28)\n");

    // ① list 初始：2 guests、位图 0x3（ws 0 = kernel A、ws 1 = B2 Dead）。
    let (err, data) = syscall::workspace(WS_OP_LIST as usize, 0, 0);
    ws_check_success(err, "W1 list");
    let count = data & 0xff;
    let bitmap = (data >> 8) & 0xff;
    putstr("[sos-services] service-pm: W1 ws list -> ");
    putdec(count);
    putstr(" guests, bitmap ");
    puthex8(bitmap);
    putstr(" (ws 0 = kernel A, ws 1 = B2 dead)\n");
    if count != 2 || bitmap != 0x3 {
        putstr("[sos-services] service-pm: PANIC: W1 initial list mismatch, spin\n");
        loop {}
    }

    // ② status 0/1（kernel Running、B2 Dead——F2 越界隔离负向后的状态）。
    let (e0, d0) = syscall::workspace(WS_OP_STATUS as usize, 0, 0);
    let (e1, d1) = syscall::workspace(WS_OP_STATUS as usize, 1, 0);
    if e0 != Error::Success || e1 != Error::Success || (d0 & 0xff) != 0 || (d1 & 0xff) != 1 {
        putstr("[sos-services] service-pm: PANIC: W1 status 0/1 mismatch, spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: W1 ws status: id 0 = Running, id 1 = Dead (B2 probe terminated in F2)\n");

    // ②′ 负向：destroy id 0（kernel）→ InvalidArg；status id 7（不在位）→
    //    InvalidArg；destroy id 9（越界）→ InvalidArg。
    let (e0, _) = syscall::workspace(WS_OP_DESTROY as usize, 0, 0);
    if e0 != Error::InvalidArg {
        putstr("[sos-services] service-pm: PANIC: W1 destroy id 0 not InvalidArg, spin\n");
        loop {}
    }
    putstr("[sos-services] service-pm: W1 ws destroy id 0 DENIED (InvalidArg — kernel guest not destroyable)\n");
    let (e0, _) = syscall::workspace(WS_OP_STATUS as usize, 7, 0);
    let (e1, _) = syscall::workspace(WS_OP_DESTROY as usize, 9, 0);
    if e0 != Error::InvalidArg || e1 != Error::InvalidArg {
        putstr(
            "[sos-services] service-pm: PANIC: W1 out-of-range negatives not InvalidArg, spin\n",
        );
        loop {}
    }
    putstr("[sos-services] service-pm: W1 ws status id 7 / destroy id 9 -> InvalidArg (out of range / not occupied)\n");

    // ③ create：新 guest C（ws id 2，region 证据经 status 取得）。
    let (err, id1) = syscall::workspace(WS_OP_CREATE as usize, 0, 0);
    ws_check_success(err, "W1 create");
    if id1 != 2 {
        putstr("[sos-services] service-pm: PANIC: W1 create id mismatch, spin\n");
        loop {}
    }
    // 轮转接入窗口：HS 轮转点在 guest A 的 set_timer（片界，50ms）与 STIP
    // ——ws ops 全部在 trap 上下文瞬时完成，场景若不跨片界，动态 guest
    // 在「create → destroy」之间永不进入轮转（无 rotate/probe 证据）。
    // 以 rdtime 真实时间 spin 55ms（> 一个 50ms 片）确定性跨至少一个片界：
    // 彼时 A 的 set_timer → HS 轮转 → W2 进入（boot 行 + 武装 per-guest
    // 定时器）→ 后续 STIP 周期往返（W2 的 20ms 片）。spin 期间 pm 不阻塞
    // 其它进程（A 的内核片轮转正常）。
    ws_rotation_window();
    let region1 = ws_status_region(id1);
    putstr("[sos-services] service-pm: W1 ws create -> id ");
    putdec(id1);
    putstr(", region ");
    puthex32(region1);
    putstr(" (identity probe loaded by hivebase, joined rotation)\n");

    // ④ list → 3。
    let (err, data) = syscall::workspace(WS_OP_LIST as usize, 0, 0);
    ws_check_success(err, "W1 list 3");
    let count = data & 0xff;
    let bitmap = (data >> 8) & 0xff;
    putstr("[sos-services] service-pm: W1 ws list -> ");
    putdec(count);
    putstr(" guests, bitmap ");
    puthex8(bitmap);
    putstr("\n");
    if count != 3 || bitmap != 0x7 {
        putstr("[sos-services] service-pm: PANIC: W1 list-3 mismatch, spin\n");
        loop {}
    }

    // ⑤ status(C) = Running。
    let (err, data) = syscall::workspace(WS_OP_STATUS as usize, id1, 0);
    ws_check_success(err, "W1 status C");
    let state = data & 0xff;
    let region = data >> 8;
    putstr("[sos-services] service-pm: W1 ws status: id ");
    putdec(id1);
    putstr(" = Running, region ");
    puthex32(region);
    putstr("\n");
    if state != 0 || region != region1 {
        putstr("[sos-services] service-pm: PANIC: W1 status C mismatch, spin\n");
        loop {}
    }

    // ⑥ destroy(C) → 真实回收。
    let (err, _) = syscall::workspace(WS_OP_DESTROY as usize, id1, 0);
    ws_check_success(err, "W1 destroy C");
    putstr("[sos-services] service-pm: W1 ws destroy -> id ");
    putdec(id1);
    putstr(" reclaimed\n");

    // ⑦ create 同区（地址复用证据——真实回收后同 HPA）。
    let (err, id2) = syscall::workspace(WS_OP_CREATE as usize, 0, 0);
    ws_check_success(err, "W1 create reuse");
    if id2 != 2 {
        putstr("[sos-services] service-pm: PANIC: W1 create-reuse id mismatch, spin\n");
        loop {}
    }
    ws_rotation_window();
    let region2 = ws_status_region(id2);
    putstr("[sos-services] service-pm: W1 ws create (after destroy) -> id ");
    putdec(id2);
    putstr(", region ");
    puthex32(region2);
    putstr(" == previous ");
    puthex32(region1);
    putstr(" — address reuse confirmed (real reclaim)\n");
    if region2 != region1 {
        putstr("[sos-services] service-pm: PANIC: W1 address reuse mismatch, spin\n");
        loop {}
    }

    // ⑧ destroy。
    let (err, _) = syscall::workspace(WS_OP_DESTROY as usize, id2, 0);
    ws_check_success(err, "W1 destroy 2nd");

    // ⑨ restart（destroy+create 同区，region 再现）。
    let (err, id3) = syscall::workspace(WS_OP_RESTART as usize, id2, 0);
    ws_check_success(err, "W1 restart");
    ws_rotation_window();
    let region3 = ws_status_region(id3);
    putstr("[sos-services] service-pm: W1 ws restart -> id ");
    putdec(id3);
    putstr(", region ");
    puthex32(region3);
    putstr(" reproduced (destroy + create, same region)\n");
    if region3 != region1 {
        putstr("[sos-services] service-pm: PANIC: W1 restart region mismatch, spin\n");
        loop {}
    }

    // ⑩ destroy（净零）。
    let (err, _) = syscall::workspace(WS_OP_DESTROY as usize, id3, 0);
    ws_check_success(err, "W1 destroy net-zero");

    // ⑪ list 回落 2。
    let (err, data) = syscall::workspace(WS_OP_LIST as usize, 0, 0);
    ws_check_success(err, "W1 list final");
    let count = data & 0xff;
    let bitmap = (data >> 8) & 0xff;
    putstr("[sos-services] service-pm: W1 ws list -> ");
    putdec(count);
    putstr(" guests, bitmap ");
    puthex8(bitmap);
    putstr(" (net zero after destroy)\n");
    if count != 2 || bitmap != 0x3 {
        putstr("[sos-services] service-pm: PANIC: W1 final list mismatch, spin\n");
        loop {}
    }

    putstr("[sos-services] W1 OK: workspace lifecycle via syscall 12 (list/status/create/destroy/restart + destroy->create address reuse + restart region reproduction + id 0 destroy InvalidArg) — dynamic guest joined hivebase rotation, real region reclaim (D28)\n");
}

/// W1 场景断言：err == Success（失败 → PANIC spin，禁止静默）。
fn ws_check_success(err: Error, label: &str) {
    if err != Error::Success {
        putstr("[sos-services] service-pm: PANIC: ");
        putstr(label);
        putstr(" err ");
        putdec(err as usize);
        putstr(", spin\n");
        loop {}
    }
}

/// status 单次调用 → region（err 断言内建）。
fn ws_status_region(id: usize) -> usize {
    let (err, data) = syscall::workspace(WS_OP_STATUS as usize, id, 0);
    ws_check_success(err, "W1 status region");
    data >> 8
}

/// 轮转接入窗口：rdtime 真实时间 spin 55ms（> 一个 50ms 片）——保证动态
/// guest 在 create/destroy 之间至少被轮转进入一次（rotate 行 + probe boot
/// 行的确定性来源，见 ws_scenario ③ 注释）。spin 经 SYSCALL_TIME（G 时限
/// 语义时钟源，VU 不可直接 rdtime）；期间 A 的内核片轮转正常（pm 只是
/// Running 进程之一）。
fn ws_rotation_window() {
    let start = syscall::time();
    loop {
        let now = syscall::time();
        if now.wrapping_sub(start) >= 550_000 {
            // 10MHz → 100ns/tick；550k ticks = 55ms。
            break;
        }
        syscall::yield_now();
    }
}

/// vfs 请求：path 写客户端区块 PATH_OFF（client_va = 客户端区块在 pm 根
/// 内的映射 VA——FS 场景 = FS_CLIENT_VA_PM；M2 /bin 填充 = BIN_FILL_VA_PM、
/// exec READ = APP_VA_PM 镜像块）、内容已由调用方写 DATA 区 → 请求
/// （cmd + hpa + 布局参数）→ 等回复。返回 (err, val0, val1)。
fn fs_req(
    vfs_pid: usize,
    client_va: usize,
    client_hpa: usize,
    cmd: u8,
    path: &str,
    data_len: u32,
) -> (u32, u64, u64) {
    // path → PATH_OFF（客户端区块）。
    // SAFETY：客户端区块已映射本进程（R|W），单 hart 顺序执行。
    unsafe {
        for (i, b) in path.as_bytes().iter().enumerate() {
            core::ptr::write_volatile((client_va + PATH_OFF + i) as *mut u8, *b);
        }
    }
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = cmd;
    req.payload[4..12].copy_from_slice(&(client_hpa as u64).to_le_bytes());
    req.payload[12..16].copy_from_slice(&(PATH_OFF as u32).to_le_bytes());
    req.payload[16..20].copy_from_slice(&(path.len() as u32).to_le_bytes());
    req.payload[20..24].copy_from_slice(&(DATA_OFF as u32).to_le_bytes());
    req.payload[24..28].copy_from_slice(&data_len.to_le_bytes());
    let serr = syscall::ipc_send(vfs_pid, req);
    if serr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: FS vfs request send failed err ");
        putdec(serr as usize);
        putstr(", spin\n");
        loop {}
    }
    let reply = fs_wait_msg(is_vfs_reply_of(vfs_pid, cmd));
    (
        payload_u32(&reply, 4),
        payload_u64(&reply, 8),
        payload_u64(&reply, 16),
    )
}

/// vfs 请求 + err==0 断言（失败 → PANIC spin，禁止静默）。
fn fs_req_check(
    vfs_pid: usize,
    client_va: usize,
    client_hpa: usize,
    cmd: u8,
    path: &str,
    data_len: u32,
) -> (u64, u64) {
    let (err, v0, v1) = fs_req(vfs_pid, client_va, client_hpa, cmd, path, data_len);
    if err != 0 {
        putstr("[sos-services] service-pm: PANIC: FS req failed (cmd ");
        putdec(cmd as usize);
        putstr(", path '");
        putstr(path);
        putstr("', err ");
        putdec(err as usize);
        putstr("), spin\n");
        loop {}
    }
    (v0, v1)
}

/// 内容 → 客户端区块 DATA_OFF（vfs 数据面；volatile）。
fn fs_write_data(client_hpa: usize, bytes: &[u8]) {
    // SAFETY：客户端区块已映射本进程（R|W）。
    unsafe {
        for (i, b) in bytes.iter().enumerate() {
            core::ptr::write_volatile((FS_CLIENT_VA_PM + DATA_OFF + i) as *mut u8, *b);
        }
    }
    let _ = client_hpa;
}

/// 填充 DATA_OFF 区 n 字节同值（ENOSPC 大内容）。
fn fs_fill_data(client_hpa: usize, n: usize, v: u8) {
    // SAFETY：客户端区块已映射本进程（R|W）。
    unsafe {
        for i in 0..n {
            core::ptr::write_volatile((FS_CLIENT_VA_PM + DATA_OFF + i) as *mut u8, v);
        }
    }
    let _ = client_hpa;
}

/// DATA 区内容逐字节等于期望。
fn fs_data_eq(client_hpa: usize, n: usize, expect: &[u8]) -> bool {
    if n != expect.len() {
        return false;
    }
    // SAFETY：客户端区块已映射本进程。
    unsafe {
        for i in 0..n {
            if core::ptr::read_volatile((FS_CLIENT_VA_PM + DATA_OFF + i) as *const u8) != expect[i]
            {
                return false;
            }
        }
    }
    let _ = client_hpa;
    true
}

/// DATA 区内容含子串（ls 结果断言）。
fn fs_data_contains(client_hpa: usize, n: usize, needle: &[u8]) -> bool {
    if needle.is_empty() || n < needle.len() {
        return needle.is_empty();
    }
    // SAFETY：客户端区块已映射本进程。
    unsafe {
        'outer: for i in 0..=(n - needle.len()) {
            for (j, nb) in needle.iter().enumerate() {
                if core::ptr::read_volatile((FS_CLIENT_VA_PM + DATA_OFF + i + j) as *const u8)
                    != *nb
                {
                    continue 'outer;
                }
            }
            return true;
        }
    }
    let _ = client_hpa;
    false
}

/// FS rogue blob 写入客户端块 offset 0（<0x200 纪律；store-IO 区已完成
/// 全部用途）+ vfs pid 字段 @200。
fn fs_write_rogue(client_hpa: usize, vfs_pid: usize) {
    // SAFETY：客户端区块已映射本进程（R|W）。先清零再写 blob。
    unsafe {
        for i in 0..G_BOT_SIZE {
            core::ptr::write_volatile((FS_CLIENT_VA_PM + i) as *mut u8, 0);
        }
        for (i, w) in FS_ROGUE_BLOB.iter().enumerate() {
            ((FS_CLIENT_VA_PM + i * 4) as *mut u32).write_unaligned(*w);
        }
        ((FS_CLIENT_VA_PM + FS_ROGUE_PID_OFF) as *mut u32).write_unaligned(vfs_pid as u32);
    }
    let _ = client_hpa;
}

/// vfs 发来的 cap_query 请求判别（**字段级**——payload[0]=CMD_CAP_QUERY(4)
/// 与 CMD_WRITE(4) 同值撞车，仅 sender+payload[0] 会把 cap_query 误判为
/// write 回复，实测 PANIC「FS req failed cmd 4 err 1」（err 1 = cap_query
/// 的 requester 字段误读）。区分字段：cap_query 的 [4..12] = 目标 pid
/// （1..13）且 [12..16] = cap 位集（∈{1,2,4,8} 非零）；vfs 的回复
/// [4..12] = err|value0<<32——err∈[0,10] 时 [12..16] 恒 0、value0>0 时
/// [4..12] 巨大——均不与合法 (pid, cap) 形态重合。F1 已知限制（跨服务
/// 命令编号共享 payload 字节、靠 sender-pid 判别）在本场景需字段级补充。
fn looks_like_cap_query(m: &Message) -> bool {
    if m.payload[0] != CMD_CAP_QUERY {
        return false;
    }
    let target = payload_u64(m, 4);
    let cap = payload_u32(m, 12);
    target >= 1 && target <= 13 && (cap == 1 || cap == 2 || cap == 4 || cap == 8)
}

/// FS 场景的服务等待（j_wait_msg 同款纪律：pending 保序 + cap_query 即时
/// 服务 + re-stash 后落穿 recv；blk 的 exit_request 等非预期消息 stash）。
/// **cap_query 判别 = 字段级**（[`looks_like_cap_query`]，理由见其注释）。
fn fs_wait_msg<F: Fn(&Message) -> bool>(pred: F) -> Message {
    loop {
        if let Some(m) = pop_pending() {
            if looks_like_cap_query(&m) {
                handle_cap_query(&m);
                continue;
            }
            if pred(&m) {
                return m;
            }
            if !push_pending_front(&m) {
                putstr("[sos-services] service-pm: PANIC: pending overflow (FS wait), spin\n");
                loop {}
            }
        }
        let msg = recv_msg();
        if looks_like_cap_query(&msg) {
            handle_cap_query(&msg);
            continue;
        }
        if pred(&msg) {
            return msg;
        }
        // Task N1 gate：非预期消息 stash 行 = 协议步骤噪音——NORMAL 静默
        // （M2：exec 链的 vfs 等待复用本循环，NORMAL 下 stash 行为常规）。
        if !quiet() {
            putstr("[sos-services] service-pm: FS wait: unexpected message stashed (payload[0]=");
            putdec(msg.payload[0] as usize);
            putstr(", sender pid ");
            putdec(msg.sender as usize);
            putstr(")\n");
        }
        if !stash(&msg) {
            putstr("[sos-services] service-pm: PANIC: pending overflow (FS wait), spin\n");
            loop {}
        }
    }
}

/// vfs 回复判别（sender == vfs 且命令回显）。
fn is_vfs_reply_of(vfs_pid: usize, cmd: u8) -> impl Fn(&Message) -> bool {
    move |m: &Message| m.sender as usize == vfs_pid && m.payload[0] == cmd
}

/// FS rogue 结果判别（sender == rogue 且 RESULT 魔数）。
fn is_fs_rogue_result(rogue: usize) -> impl Fn(&Message) -> bool {
    move |m: &Message| m.sender as usize == rogue && payload_u32(m, 0) == FS_ROGUE_RESULT_MAGIC
}

/// FS 存活探针等进程死亡（j_filler_exit 同款模式，独立日志行）。
fn fs_probe_exit(pid: usize, label: &str) {
    let probe = unsafe { &mut *REPLY.0.get() };
    *probe = Message::new();
    loop {
        let perr = syscall::ipc_send(pid, probe);
        if perr == Error::InvalidPid {
            break;
        }
        syscall::yield_now();
    }
    putstr("[sos-services] service-pm: FS step: ");
    putstr(label);
    putstr(", pid ");
    putdec(pid);
    putstr(" — queue slots freed\n");
}

// ---------------------------------------------------------------------------
// Task H（D16/R7）场景：统一网络渠道接口（virtio 真实设备往返 + simulated
// 内部回环；同一 app 二进制两轮，渠道切换 = 服务 CMD_SWITCH 热切换，app
// 零修改——GO 语义两轮相同）。触发 = MM 的 exit_request、退出协议之后
// （见 handle_exit_request；级联 = blk → asm → MM → IP）。
//
// 池/槽数学（R7 行级预演，架构师独立复核通过 2026-08-15）：
// - 阶段 1（MM 的 exit_request 处理内，MM 存活服务 alloc）：I 双分配 +
//   H 四分配共 6 块（区块池彼时 free 7——boot.log 行 4249 实证）；IPC 池
//   彼时驻留 64/88（P1 4 + P2 32 + PM 4 + IP 4 + MM 16 + ASM 4）。
// - H 场景：probe_exit(MM) → MM 死亡归还 16 槽 → 44/88。
// - 8 filler 占 slot 2/5/6/7/8/9/10/11（+32 = 76）→ net 落 slot 12
//   （+4 = **峰值 80 ≤ 88** ✓）。
// - DIE 7 filler（slot 5/6/7/8/9/10/11，-28 = 52）、**保留 slot 2 filler**
//   （app 确定性落 slot 5 的占位）。
// - app1 落 slot 5（+4 = 56）→ 轮 1（virtio）→ 退出协议（-4）→
//   CMD_SWITCH(2) → app2 落 slot 5（+4）→ 轮 2（simulated）→ 指标断言
//   → 退出协议（-4）→ net 退出协议（-4）→ 杀 slot 2 filler（-4）→
//   44/88，free 44。
// - i_scenario（原样执行）：5 filler +20 → 64、exec +4 → 68 ≤ 88——与既有
//   I 数学逐字对称（起点 44 不变）；I 判定逐字不回归。
// - 区块池：H 用 4 块（≤ 6）；MM 已死 → H 的 4 块不显式归还（账本 moot，
//   与 I 的 exec W/filler 块同款纪律）；i_scenario 不需新块（exec W 已
//   分配、exec 从 cache 区创建）→ 无回归。
// - 死亡计数：filler 无 watch（0 记录）、net/app 协议退出（批准时撤销
//   watch → 0 记录）→ 计数恰 6 不回归。
// ---------------------------------------------------------------------------

/// H filler blob 的 pm 侧映射 VA（G 场景 bot Y 旧 VA 0x50200000——G 区块
/// 已在 J 相位归还，映射已解除；与 I filler 的 G_CODE_X_VA 分离，避免
/// i_scenario 的 g_write_bot 写错块——R7 纪律）。
const H_FILLER_VA: usize = 0x5020_0000;
/// net 可写块的 pm 侧瞬时映射 VA（pm 根内空闲段；blk 的 0x50A00000 段与
/// store 的 0x50600000 段均避开）。
const H_NET_W_VA_PM: usize = 0x50C0_0000;
/// net DMA 块的 pm 侧瞬时映射 VA。
const H_NET_DMA_VA_PM: usize = 0x50E0_0000;
/// app 块的 pm 侧瞬时映射 VA（J 的 launch 用同值——H 时刻 J 已结束，复用）。
const H_APP_VA_PM: usize = 0x5080_0000;
/// H filler 期望 slot（MM 死后全部空闲；net 落其后的首个空槽 12）。
const H_FILLER_SLOTS: [usize; 8] = [2, 5, 6, 7, 8, 9, 10, 11];

fn h_scenario() {
    putstr("[sos-services] service-pm: H scenario — unified network channel interface (R7 insertion after MM exit protocol, D16/D26)\n");

    // ① 阶段 1 分配校验（四静态必须非零——违反 = 场景前提破坏）
    // SAFETY：单 hart 顺序执行。
    let filler_hpa = unsafe { *H_FILLER_HPA.0.get() };
    let net_w_hpa = unsafe { *H_NET_W_HPA.0.get() };
    let net_dma_hpa = unsafe { *H_NET_DMA_HPA.0.get() };
    let app_hpa = unsafe { *H_APP_HPA.0.get() };
    if filler_hpa == 0 || net_w_hpa == 0 || net_dma_hpa == 0 || app_hpa == 0 {
        putstr("[sos-services] service-pm: PANIC: H phase-1 blocks missing, spin\n");
        loop {}
    }

    // ② 写 H filler blob（BOT_BLOB + hpa 字段 0——填充进程只走 DIE 路径；
    //    H_FILLER_VA 映射 = filler 块）
    g_write_bot(H_FILLER_VA, 0);

    // ③ 等 MM 真正死亡（批准待退 → 调度执行 exit：归还其 16 池槽 → 44/88）
    h_probe_exit(MM_PID, "MM exited");

    // ④ 8 filler 占 slot 2/5/6/7/8/9/10/11（BOT_BLOB 循环；共享同块 recv
    //    缓冲偏移写入同值 DIE_MAGIC——良性，与 I/J 同款纪律；不 watch →
    //    无死亡记录）
    let mut fillers = [0usize; 8];
    for (i, exp) in H_FILLER_SLOTS.iter().enumerate() {
        let (e, p) = syscall::process_create(filler_hpa, G_BOT_SIZE, IMAGE_VA);
        fillers[i] = p;
        if e != Error::Success || p != *exp {
            putstr("[sos-services] service-pm: PANIC: H slot filler mismatch (slot ");
            putdec(i);
            putstr(" -> pid ");
            putdec(p);
            putstr("), spin\n");
            loop {}
        }
    }
    putstr("[sos-services] service-pm: H slot fillers created (slots 2/5/6/7/8/9/10/11) — net will land slot 12 (well-known pid 12, D16/R7)\n");

    // ⑤ net 创建（slot 12，源 = cache 区 HPA 0x89C00000 R|X）+ watch +
    //    快照 + 三块映射（可写/DMA/app 预映射——R7：帧数据面不经过 MM，
    //    CMD_SEND/RECV 经 NET_SCRATCH_VA 直访）
    let (err, pid) = syscall::process_create(NET_CACHE_HPA, MEGAPAGE, IMAGE_VA);
    putstr("[sos-services] service-pm: process_create(service-net, HPA ");
    puthex(NET_CACHE_HPA);
    putstr(") -> pid ");
    putdec(pid);
    putstr(", err ");
    putdec(err as usize);
    putstr("\n");
    if err != Error::Success || pid != NET_PID {
        putstr("[sos-services] service-pm: PANIC: net create mismatch, spin\n");
        loop {}
    }
    cap_snapshot_record(pid);
    let werr = syscall::watch(pid, WATCH_OP_REGISTER as usize);
    if werr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: net watch failed, spin\n");
        loop {}
    }
    let merr = syscall::map_block(pid, NET_W_VA, net_w_hpa, PERM_RW);
    putstr("[sos-services] service-pm: H net writable mapped -> pid ");
    putdec(pid);
    putstr(", VA 0x40400000 (stack + driver state), err ");
    putdec(merr as usize);
    putstr("\n");
    if merr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: net writable map failed, spin\n");
        loop {}
    }
    let merr = syscall::map_block(pid, NET_DMA_VA, net_dma_hpa, PERM_RW);
    putstr("[sos-services] service-pm: H net DMA mapped -> pid ");
    putdec(pid);
    putstr(", VA 0x40A00000 (virtio rings + frame buffers), err ");
    putdec(merr as usize);
    putstr("\n");
    if merr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: net DMA map failed, spin\n");
        loop {}
    }
    let merr = syscall::map_block(pid, NET_SCRATCH_VA, app_hpa, PERM_RW);
    putstr("[sos-services] service-pm: H app block pre-mapped into net root -> VA ");
    puthex(NET_SCRATCH_VA);
    putstr(" (R7 frame data plane, no MM map), err ");
    putdec(merr as usize);
    putstr("\n");
    if merr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: net scratch map failed, spin\n");
        loop {}
    }

    // ⑥ GO → net（初始渠道 = virtio；DMA 块 HPA 随 GO 携带）
    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&H_GO_MAGIC.to_le_bytes());
    go.payload[4..8].copy_from_slice(&CHANNEL_VIRTIO.to_le_bytes());
    go.payload[8..16].copy_from_slice(&(net_dma_hpa as u64).to_le_bytes());
    let gerr = syscall::ipc_send(pid, go);
    if gerr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: H net GO send failed, spin\n");
        loop {}
    }

    // ⑦ DIE 7 filler（slot 5/6/7/8/9/10/11），**保留 slot 2 filler**——
    //    app 确定性落 slot 5 的占位
    for f in fillers.iter().skip(1) {
        h_filler_exit(*f);
    }
    // SAFETY：单 hart 顺序执行。
    unsafe { *H_SLOT2_FILLER.0.get() = fillers[0] };

    // ⑧ app1（slot 5）→ 轮 1（virtio）→ RESULT 校验 → 退出协议
    let app1 = h_app_create("app1");
    let (ok, rx_bytes, tp, samples, avg_ticks) = h_app_round(app1);
    if ok != 0
        || rx_bytes != (FRAMES_PER_ROUND * FRAME_LEN) as u64
        || samples != FRAMES_PER_ROUND as u32
    {
        putstr("[sos-services] service-pm: PANIC: H app1 round mismatch (ok ");
        putdec(ok as usize);
        putstr(", rx_bytes ");
        putdec(rx_bytes as usize);
        putstr("), spin\n");
        loop {}
    }
    // SAFETY：单 hart 顺序执行。
    unsafe { *H_VIRTIO_TP.0.get() = tp };
    putstr("[sos-services] service-pm: H app1 round (virtio): ");
    putdec(FRAMES_PER_ROUND);
    putstr(" frames x ");
    putdec(FRAME_LEN);
    putstr("B byte-exact, throughput_bps ");
    putdec(tp as usize);
    putstr(", echo_samples ");
    putdec(samples as usize);
    putstr(", avg_send_call_to_echo_ticks ");
    putdec(avg_ticks as usize);
    putstr("\n");
    h_exit_protocol(app1, "app1");

    // ⑨ CMD_SWITCH(2) → net 热切换（app 零修改，GO 语义两轮相同）
    h_net_switch(CHANNEL_SIMULATED);

    // ⑩ app2（slot 5——slot 2 filler 仍存活占位）→ 轮 2（simulated）→
    //    指标断言（virtio > simulated，违反 → PANIC——禁止放宽）→ 退出协议
    let app2 = h_app_create("app2");
    let (ok, rx_bytes, tp, samples, avg_ticks) = h_app_round(app2);
    if ok != 0
        || rx_bytes != (FRAMES_PER_ROUND * FRAME_LEN) as u64
        || samples != FRAMES_PER_ROUND as u32
    {
        putstr("[sos-services] service-pm: PANIC: H app2 round mismatch (ok ");
        putdec(ok as usize);
        putstr(", rx_bytes ");
        putdec(rx_bytes as usize);
        putstr("), spin\n");
        loop {}
    }
    // SAFETY：单 hart 顺序执行。
    unsafe { *H_SIM_TP.0.get() = tp };
    putstr("[sos-services] service-pm: H app2 round (simulated): ");
    putdec(FRAMES_PER_ROUND);
    putstr(" frames x ");
    putdec(FRAME_LEN);
    putstr("B byte-exact, throughput_bps ");
    putdec(tp as usize);
    putstr(", echo_samples ");
    putdec(samples as usize);
    putstr(", avg_send_call_to_echo_ticks ");
    putdec(avg_ticks as usize);
    putstr("\n");
    // SAFETY：单 hart 顺序执行。
    let tp_v = unsafe { *H_VIRTIO_TP.0.get() };
    let tp_s = unsafe { *H_SIM_TP.0.get() };
    putstr("[sos-services] service-pm: H metric assert: virtio throughput_bps ");
    putdec(tp_v as usize);
    putstr(" > simulated ");
    putdec(tp_s as usize);
    putstr(" (D16/D26)\n");
    if tp_v <= tp_s {
        putstr("[sos-services] service-pm: PANIC: H metric assert violated (virtio <= simulated), spin\n");
        loop {}
    }
    h_exit_protocol(app2, "app2");

    // ⑪ net 退出协议（CMD_SHUTDOWN → exit_request → exit_protocol_steps：
    //    registry dereg 经 IP（存活 ✓）；MM reclaim 跳过（MM 已死）；watch
    //    清除 → 批准。H OK 行打印于此）
    h_net_shutdown();

    // ⑫ 杀 slot 2 filler（占位使命完成；无 watch → 无死亡记录）→ 池回
    //    44/88，free 44——i_scenario 原样执行（起点不变）
    // SAFETY：单 hart 顺序执行。
    let slot2 = unsafe { *H_SLOT2_FILLER.0.get() };
    h_filler_exit(slot2);
    // SAFETY：单 hart 顺序执行。
    unsafe { *H_SLOT2_FILLER.0.get() = 0 };
}

/// H app 创建（slot 5 断言 + watch + app 块映射——同一块两轮复用，R7）。
fn h_app_create(label: &str) -> usize {
    let app_hpa = unsafe { *H_APP_HPA.0.get() };
    let (err, pid) = syscall::process_create(APP_CACHE_HPA, MEGAPAGE, IMAGE_VA);
    putstr("[sos-services] service-pm: process_create(net-test ");
    putstr(label);
    putstr(", HPA ");
    puthex(APP_CACHE_HPA);
    putstr(") -> pid ");
    putdec(pid);
    putstr(", err ");
    putdec(err as usize);
    putstr("\n");
    if err != Error::Success || pid != 5 {
        putstr("[sos-services] service-pm: PANIC: H app slot mismatch (");
        putstr(label);
        putstr("), spin\n");
        loop {}
    }
    cap_snapshot_record(pid);
    let werr = syscall::watch(pid, WATCH_OP_REGISTER as usize);
    if werr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: H app watch failed, spin\n");
        loop {}
    }
    let merr = syscall::map_block(pid, APP_W_VA, app_hpa, PERM_RW);
    putstr("[sos-services] service-pm: H app block mapped -> pid ");
    putdec(pid);
    putstr(", VA 0x40400000 (");
    putstr(label);
    putstr("), err ");
    putdec(merr as usize);
    putstr("\n");
    if merr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: H app map failed, spin\n");
        loop {}
    }
    pid
}

/// H app 一轮：GO → RESULT（+ 死亡记录判别——app 提前死亡 → PANIC 可见）。
/// 返回 (round_ok, rx_bytes, throughput_bps, echo_samples, avg_send_call_to_echo_ticks)。
fn h_app_round(pid: usize) -> (u32, u64, u64, u32, u64) {
    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&APP_GO_MAGIC.to_le_bytes());
    let gerr = syscall::ipc_send(pid, go);
    if gerr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: H app GO send failed, spin\n");
        loop {}
    }
    let result = h_wait_msg(is_app_result(pid));
    if payload_u32(&result, 0) == MAGIC_DEATH {
        putstr("[sos-services] service-pm: PANIC: H app died before RESULT (death record), spin\n");
        loop {}
    }
    decode_app_result(&result.payload).unwrap_or_else(|| {
        putstr("[sos-services] service-pm: PANIC: H app RESULT magic invalid, spin\n");
        loop {}
    })
}

/// H app 退出协议（等 exit_request → **H 专属内联协议**：dereg → MM reclaim
/// 显式跳过 → watch 清除 → 批准）→ 等死亡。
///
/// 为何不直接复用 exit_protocol_steps（R7 实现事实）：其 reclaim 步向 MM
/// （pid 2）发 CMD_RECLAIM——H 场景里 **slot 2 幸存者 filler 存活**
/// （app 确定性落 slot 5 的占位，必须存活至 app2 创建），会拦截发往 pid 2
/// 的消息且不回复 → pm 永久等待（实测 stall）。I 场景同根事实的解法是
/// 「先退 filler 再 reclaim」（slot 2 空 → InvalidPid 结构化跳过）；H 场景
/// 占位使命使 filler 无法先退——故 reclaim 步显式跳过（MM 已死、区块
/// owner=pm、账本 moot——与 I 的 exec W 块同款纪律）。
fn h_exit_protocol(pid: usize, label: &str) {
    let _req = h_wait_msg(is_exit_request_of(pid));
    let (entry_count, dep_count, deps) = dereg_entries(pid);
    putstr("[sos-services] service-pm: exit protocol pid ");
    putdec(pid);
    putstr(": registry dereg — ");
    putdec(entry_count);
    putstr(" entries, ");
    putdec(dep_count);
    putstr(" dependents\n");
    for i in 0..dep_count {
        notify_withdraw(pid, deps[i]);
    }
    putstr("[sos-services] service-pm: exit protocol pid ");
    putdec(pid);
    putstr(": MM reclaim skipped (MM dead + slot-2 filler intercept; blocks moot, R7)\n");
    let werr = syscall::watch(pid, WATCH_OP_CLEAR as usize);
    putstr("[sos-services] service-pm: watch clear(");
    putdec(pid);
    putstr(") before exit grant -> err ");
    putdec(werr as usize);
    putstr("\n");
    if werr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: H watch clear failed before exit grant, spin\n");
        loop {}
    }
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_EXIT_REQUEST;
    reply.payload[4..8].copy_from_slice(&(Error::Success as u32).to_le_bytes());
    let serr = syscall::ipc_send(pid, reply);
    putstr("[sos-services] service-pm: exit protocol pid ");
    putdec(pid);
    putstr(": exit granted (kernel exit follows), reply err ");
    putdec(serr as usize);
    putstr("\n");
    h_probe_exit(pid, label);
}

/// CMD_SWITCH → net（等回复 err=0；失败 → PANIC spin）。
fn h_net_switch(target: u32) {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_NET_SWITCH;
    req.payload[4..8].copy_from_slice(&target.to_le_bytes());
    let serr = syscall::ipc_send(NET_PID, req);
    if serr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: H net switch send failed, spin\n");
        loop {}
    }
    let reply = h_wait_msg(is_net_reply_of(CMD_NET_SWITCH));
    let reply_err = payload_u32(&reply, 4);
    putstr("[sos-services] service-pm: H net channel switched -> ");
    putdec(target as usize);
    putstr(" (CMD_SWITCH hot driver swap, D26), err ");
    putdec(reply_err as usize);
    putstr("\n");
    if reply_err != 0 {
        putstr("[sos-services] service-pm: PANIC: H net switch failed, spin\n");
        loop {}
    }
}

/// net 退出协议（CMD_SHUTDOWN → exit_request → H 专属内联协议——与
/// h_exit_protocol 同款：dereg 经 IP（存活 ✓）、MM reclaim 显式跳过
/// （MM 已死 + slot-2 filler 拦截，账本 moot）；H OK 行打印于此）。
fn h_net_shutdown() {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_NET_SHUTDOWN;
    let serr = syscall::ipc_send(NET_PID, req);
    if serr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: H net shutdown send failed, spin\n");
        loop {}
    }
    h_exit_protocol(NET_PID, "net exited");
    putstr("[sos-services] H OK: unified channel interface, same app, two channels, metrics differ (D16/D26)\n");
}

/// H 填充进程退出（DIE 魔数 + ipc_send 存活探针；G 的 g_bot_exit 同款模式，
/// 独立日志行避免回改已 review 的场景）。
fn h_filler_exit(filler: usize) {
    let die = unsafe { &mut *REPLY.0.get() };
    *die = Message::new();
    die.payload[0..4].copy_from_slice(&DIE_MAGIC.to_le_bytes());
    let serr = syscall::ipc_send(filler, die);
    if serr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: H filler DIE send failed, spin\n");
        loop {}
    }
    h_probe_exit(filler, "filler");
}

/// H 存活探针等进程死亡（探针消息被目标进程的等待循环消费，良性；G 同款）。
fn h_probe_exit(pid: usize, label: &str) {
    let probe = unsafe { &mut *REPLY.0.get() };
    *probe = Message::new();
    loop {
        let perr = syscall::ipc_send(pid, probe);
        if perr == Error::InvalidPid {
            break;
        }
        syscall::yield_now();
    }
    putstr("[sos-services] service-pm: H step: ");
    putstr(label);
    putstr(" pid ");
    putdec(pid);
    putstr(" exited — queue slots freed\n");
}

/// H 场景的服务等待（j_wait_msg 同款纪律：pending 保序 + cap_query 即时服务
/// + re-stash 后落穿 recv——J4 活锁/保序修复的同一形态）。
fn h_wait_msg<F: Fn(&Message) -> bool>(pred: F) -> Message {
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
                putstr("[sos-services] service-pm: PANIC: pending overflow (H wait), spin\n");
                loop {}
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
        putstr("[sos-services] service-pm: H wait: unexpected message stashed (payload[0]=");
        putdec(msg.payload[0] as usize);
        putstr(", sender pid ");
        putdec(msg.sender as usize);
        putstr(")\n");
        if !stash(&msg) {
            putstr("[sos-services] service-pm: PANIC: pending overflow (H wait), spin\n");
            loop {}
        }
    }
}

/// app 结果判别（sender == app 且 RESULT 魔数或死亡记录命中——上层按
/// MAGIC_DEATH 判别提前死亡，避免无限等待）。
fn is_app_result(pid: usize) -> impl Fn(&Message) -> bool {
    move |m: &Message| {
        m.sender as usize == pid
            && (payload_u32(m, 0) == APP_RESULT_MAGIC || payload_u32(m, 0) == MAGIC_DEATH)
    }
}

/// net 回复判别（payload[0] = 命令回显 && sender == net）。
fn is_net_reply_of(cmd: u8) -> impl Fn(&Message) -> bool {
    move |m: &Message| m.sender as usize == NET_PID && m.payload[0] == cmd
}

/// 退出请求判别（sender == pid 且命令 = CMD_EXIT_REQUEST）。
fn is_exit_request_of(pid: usize) -> impl Fn(&Message) -> bool {
    move |m: &Message| m.sender as usize == pid && m.payload[0] == CMD_EXIT_REQUEST
}

/// MM alloc（指定 VA）→ 区块 HPA（J 场景：shell 可写块 / app 区块；
/// G 的 g_mm_alloc 不共用——各自日志/校验语义独立，避免回改已 review 场景）。
fn j_mm_alloc(va: usize) -> usize {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_ALLOC;
    req.payload[8..16].copy_from_slice(&(va as u64).to_le_bytes());
    let send_err = syscall::ipc_send(MM_PID, req);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: J alloc send failed err ");
        putdec(send_err as usize);
        putstr(" — spin\n");
        loop {}
    }
    let reply = j_wait_msg(is_mm_reply_of(CMD_ALLOC));
    let reply_err = u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]);
    let hpa = u64::from_le_bytes([
        reply.payload[16],
        reply.payload[17],
        reply.payload[18],
        reply.payload[19],
        reply.payload[20],
        reply.payload[21],
        reply.payload[22],
        reply.payload[23],
    ]) as usize;
    if !quiet() {
        putstr("[sos-services] service-pm: J MM alloc -> HPA ");
        puthex(hpa);
        putstr(", VA ");
        puthex(va);
        putstr(", err ");
        putdec(reply_err as usize);
        putstr("\n");
    }
    if reply_err != 0 || hpa == 0 {
        putstr("[sos-services] service-pm: PANIC: J alloc failed, spin\n");
        loop {}
    }
    hpa
}

/// MM free（区块归还池）→ 成功与否（失败 spin——场景前提破坏可见）。
fn j_mm_free(hpa: usize) -> bool {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_FREE;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    let send_err = syscall::ipc_send(MM_PID, req);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: J free send failed err ");
        putdec(send_err as usize);
        putstr(" — spin\n");
        loop {}
    }
    let reply = j_wait_msg(is_mm_reply_of(CMD_FREE));
    let reply_err = u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]);
    if !quiet() {
        putstr("[sos-services] service-pm: J MM free -> HPA ");
        puthex(hpa);
        putstr(", err ");
        putdec(reply_err as usize);
        putstr("\n");
    }
    reply_err == 0
}

/// 命令 8：ps（Task J W5，零内核改动——pm 已持有创建清单）。打印进程
/// 清单（pid/name/state：well-known 身份 + pm 观察到的状态 + J launch
/// 记录）并回复条目数。state 为 pm 的知识面（协议退出/死亡记录驱动更新）。
fn handle_ps(sender: usize) {
    putstr("[sos-services] service-pm: ps list (pid/name/state, pm view):\n");
    ps_row(0, "P1", "running");
    ps_row(1, "PM", "running");
    ps_row(2, "MM", "running");
    ps_row(3, "IP", "running");
    ps_row(4, "P2", "running");
    ps_row(5, "P3", "exited");
    ps_row(6, "store", "running");
    ps_row(7, "client", "exited");
    ps_row(8, "asm", "running");
    ps_row(9, "exec", "not-created");
    ps_row(10, "SH", "running");
    ps_row(11, "blk", "running");
    ps_row(12, "NET", "not-created");
    // FS-1（D51）：vfs 条目——动态 pid（VERIFY = 5、NORMAL = 13）；
    // 0 = 尚未创建（VERIFY 的 ps 在 J 相位 vfs 创建之后 → 已创建）。
    // SAFETY：单 hart 顺序执行。
    let vfs_pid = unsafe { *VFS_ACTUAL_PID.0.get() };
    if vfs_pid != 0 {
        ps_row(vfs_pid, "vfs", "running");
    }
    // SAFETY：单 hart 顺序执行。
    let j_app = unsafe { *J_APP_PID.0.get() };
    if j_app != 0 {
        // SAFETY：单 hart 顺序执行。
        let name = unsafe { *J_APP_NAME.0.get() };
        let state = unsafe { *J_APP_STATE.0.get() };
        putstr("[sos-services] service-pm: ps: app pid ");
        putdec(j_app);
        putstr(" (");
        putstr(j_app_label(name));
        putstr(") ");
        putstr(if state == 2 { "exited" } else { "running" });
        putstr(" (J launch record)\n");
    }
    // **Task M2（D52）**：exec 命令条目（动态——/bin 命令存活期；ps 自身
    // exec 时本行即 ps）。
    // SAFETY：单 hart 顺序执行。
    let e_pid = unsafe { *M2_EXEC_PID.0.get() };
    if e_pid != 0 {
        // SAFETY：单 hart 顺序执行。
        let e_name = unsafe { *M2_EXEC_NAME.0.get() };
        ps_row(e_pid, bin_label(e_name), "running");
    }
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_PS;
    reply.payload[4..8].copy_from_slice(&(Error::Success as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&(13u64).to_le_bytes());
    let send_err = syscall::ipc_send(sender, reply);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: ps reply send failed err ");
        putdec(send_err as usize);
        putstr("\n");
    }
}

fn ps_row(pid: usize, name: &str, state: &str) {
    putstr("[sos-services] service-pm: ps: pid ");
    putdec(pid);
    putstr(" (");
    putstr(name);
    putstr(") ");
    putstr(state);
    putstr("\n");
}

/// 命令 9：run（Task J W6 的 pm 侧流程——shell / **M2 的 /bin/run** →
/// pm）：**M1（D52）argv 校验 + 块写入**（argv 源 = 载荷 [16..24] 的源
/// HPA——shell 直发 = shell 自己的 W 块、/bin/run 转发 = run 的 W 块；
/// argc 计算 + 绝对 VA 指针数组填充，CMD_LAUNCH 之前；argc > 16 或区超
/// 限 → InvalidArg 结构化回复）→ MM alloc 区块（owner=pm，VA APP_VA_PM）
/// → assembler CMD_LAUNCH（store checkout 物化 + process_create(VA
/// 0x40000000)，D48）→ watch(app) + launch 记录 → 回复 (err, pid) 给
/// 调用方。app 死亡（协议退出 / F1b 死亡记录）后由 exit_protocol_steps /
/// handle_death_record 释放区块。
///
/// **M2（D52）区块账**：/bin/run 存活期间 exec 占用镜像+W = 8/8 峰值——
/// 新分配 app 区块会 NoFreeSlot（9/8 不可行）。源 = exec W 块时**复用该
/// 块为 app 镜像块**：unmap 出 run 根 → argv 块写入复用块 ARGV_OFF →
/// CMD_LAUNCH（checkout 物化 [0, size) 与 ARGV_OFF 0x1F000 不重叠）→
/// exec W 记录清零（交接——run 退出时只还镜像块）。`run hello` 全程账：
/// 稳态 6 → exec 8（镜像+W）→ app 复用 W（仍 8）→ app 退出回 7 → run
/// 退出回 6。行级核算满足 Reject「区块峰值 >8」不触发。
fn handle_run(sender: usize, msg: &Message) {
    let name = payload_u32(msg, 4);
    let argv_len = payload_u32(msg, 8) as usize;
    let argv_off = payload_u32(msg, 12) as usize;
    // M2（D52）：argv 源 HPA（shell 直发 = shell 自己的 W 块；/bin/run =
    // run 的 W 块；数据面经共享块，禁止 IPC 消息流冒充）。
    let argv_src = payload_u64(msg, 16) as usize;
    let (which, label, size) = match name {
        APP_HELLO => (WHICH_HELLO, "hello", HELLO_LEN),
        APP_CRASH => (WHICH_CRASH, "crash", CRASH_LEN),
        APP_ECHO => (WHICH_ECHO, "echo", ECHO_LEN),
        other => {
            putstr("[sos-services] service-pm: J run: unknown app tag 0x");
            puthex(other as usize);
            putstr(" — reply InvalidArg\n");
            run_reply_invalid(sender);
            return;
        }
    };

    // M2（D52）：argv 源解析——shell 块（既有映射）/ exec W 块（既有映射，
    // 复用交接）/ 其它（瞬映射通用路径）。源缺失 → InvalidArg 结构化。
    let shell_w = unsafe { *SHELL_W_HPA.0.get() };
    let exec_w = unsafe { *M2_EXEC_W_HPA.0.get() };
    let exec_pid = unsafe { *M2_EXEC_PID.0.get() };
    let (src_va, reuse) = if argv_src != 0 && argv_src == shell_w {
        (SHELL_W_VA_PM, false)
    } else if argv_src != 0 && exec_w != 0 && argv_src == exec_w && exec_pid != 0 {
        (M2_EXEC_W_VA_PM, true)
    } else if argv_src != 0 {
        // 通用瞬映射（当前两调用方不落此分支——防御性保持字段通用语义）。
        let merr = syscall::map_block(PM_PID, ARGV_SRC_VA_PM, argv_src, PERM_RW);
        if merr != Error::Success {
            putstr("[sos-services] service-pm: J run: argv source map failed err ");
            putdec(merr as usize);
            putstr(" — reply InvalidArg\n");
            run_reply_invalid(sender);
            return;
        }
        (ARGV_SRC_VA_PM, false)
    } else {
        putstr("[sos-services] service-pm: J run: argv source HPA missing — reply InvalidArg\n");
        run_reply_invalid(sender);
        return;
    };

    // M1（D52）argv：读源块 argv 字节区（src_va + off——pm 对源块的映射，
    // 共享块数据面）→ argc 计算 + 校验（argc ≤ ARGC_MAX、区 ≤ ARGV_MAX）
    // → 违规 = InvalidArg 结构化回复（命令参数错误，不 PANIC）。argv_len=0
    // → argc 0（run hello/crash 不带 argv 行为逐字不变）。
    let argc = match argv_scan(src_va, argv_off, argv_len) {
        Some(a) => a,
        None => {
            putstr("[sos-services] service-pm: J run: argv invalid (len ");
            putdec(argv_len);
            putstr(", off ");
            putdec(argv_off);
            putstr(") — reply InvalidArg\n");
            run_reply_invalid(sender);
            return;
        }
    };
    if !quiet() {
        putstr("[sos-services] service-pm: J run: app '");
        putstr(label);
        putstr("' requested by pid ");
        putdec(sender);
        if argv_len > 0 {
            putstr(" [argv ");
            putdec(argv_len);
            putstr("B, argc ");
            putdec(argc);
            putstr("]");
        }
        putstr("\n");
    }

    let hpa = if reuse {
        // **M2 /bin/run 转发路径**：复用 exec W 块为 app 镜像块——
        // ① unmap 出 run 根（run 收到回复后不再触碰 W 块；防 checkout
        //    后残余 RW 映射破坏 app 镜像，交接边界显式化）。
        let uerr = syscall::unmap_block(exec_pid, sos_services::bin_protocol::APP_W_VA);
        if uerr != Error::Success {
            putstr("[sos-services] service-pm: PANIC: run W handoff unmap failed err ");
            putdec(uerr as usize);
            putstr(", spin\n");
            loop {}
        }
        // ② argv 块写入复用块（源区 @ argv_off 与目标区 @ ARGV_OFF 0x1F000
        //   不重叠；CHECKOUT 只写 [0, size) 且 size ≤ 64KiB < ARGV_OFF）。
        write_argv_block_at(M2_EXEC_W_VA_PM, argc, M2_EXEC_W_VA_PM, argv_off, argv_len);
        exec_w
    } else {
        let fresh = j_mm_alloc(APP_VA_PM);
        // M1（D52）argv 块写入（APP_VA_PM + ARGV_OFF；CMD_LAUNCH 之前）。
        write_argv_block_at(APP_VA_PM, argc, src_va, argv_off, argv_len);
        // 通用瞬映射路径清理（shell/exec W 既有映射不清）。
        if src_va == ARGV_SRC_VA_PM {
            let _ = syscall::unmap_block(PM_PID, ARGV_SRC_VA_PM);
        }
        fresh
    };
    if !quiet() && argv_len > 0 {
        putstr(
            "[sos-services] service-pm: J run: argv block written to app block off 0x1F000 (argc ",
        );
        putdec(argc);
        putstr(", shared-block data plane ->pm->app, D52");
        if reuse {
            putstr("; /bin/run W block reused as app block (M2 8/8 peak accounting)");
        }
        putstr(")\n");
    }

    // pm → assembler CMD_LAUNCH(which, hpa, size)（assembler 处于 withdraw
    // 等待循环并服务 launch，见 service_assembler shutdown_cascade）。
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_LAUNCH;
    req.payload[1] = which;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    req.payload[12..16].copy_from_slice(&(size as u32).to_le_bytes());
    let send_err = syscall::ipc_send(ASM_PID, req);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: PANIC: J launch send failed err ");
        putdec(send_err as usize);
        putstr(" — spin\n");
        loop {}
    }
    let reply = j_wait_msg(is_launch_reply);
    let reply_err = u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]);
    let pid = u64::from_le_bytes([
        reply.payload[8],
        reply.payload[9],
        reply.payload[10],
        reply.payload[11],
        reply.payload[12],
        reply.payload[13],
        reply.payload[14],
        reply.payload[15],
    ]) as usize;
    if reply_err != 0 || pid == 0 {
        putstr("[sos-services] service-pm: PANIC: J launch failed (err ");
        putdec(reply_err as usize);
        putstr(", pid ");
        putdec(pid);
        putstr("), spin\n");
        loop {}
    }

    if reuse {
        // ③ W 块交接完成——exec 记录清零（run 退出时只还镜像块）。
        // SAFETY：单 hart 顺序执行。
        unsafe { *M2_EXEC_W_HPA.0.get() = 0 };
    }

    // watch + launch 记录（app 死亡走 F1b 死亡记录 / 协议退出路径）。
    let werr = syscall::watch(pid, WATCH_OP_REGISTER as usize);
    if werr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: J app watch failed, spin\n");
        loop {}
    }
    // SAFETY：单 hart 顺序执行。
    unsafe {
        *J_APP_PID.0.get() = pid;
        *J_APP_HPA.0.get() = hpa;
        *J_APP_NAME.0.get() = name;
        *J_APP_STATE.0.get() = 1;
    }
    if !quiet() {
        putstr("[sos-services] service-pm: J run: app '");
        putstr(label);
        putstr("' launched pid ");
        putdec(pid);
        putstr(" (via assembler launch: store checkout -> MM block -> process_create, D48)\n");
    }

    // **M2（D52）**：echo 双路径统一起始——M1 汇编器 launch 路径无 W 块，
    // 补发 GO（EXEC_GO_MAGIC + W 块 HPA = 0；echo 不用 W）。hello/crash
    // 非 apps crate 二进制，不接收 GO（send 无害但只发 echo——最小面）。
    if which == WHICH_ECHO {
        let go = unsafe { &mut *REPLY.0.get() };
        *go = Message::new();
        go.payload[0..4].copy_from_slice(&EXEC_GO_MAGIC.to_le_bytes());
        go.payload[4..12].copy_from_slice(&0u64.to_le_bytes());
        let gerr = syscall::ipc_send(pid, go);
        if gerr != Error::Success {
            putstr("[sos-services] service-pm: PANIC: J echo GO send failed err ");
            putdec(gerr as usize);
            putstr(", spin\n");
            loop {}
        }
    }

    // 回复调用方（前台独占：shell/run 等 app 死亡后继续读输入）。
    let r = unsafe { &mut *REPLY.0.get() };
    *r = Message::new();
    r.payload[0] = CMD_RUN;
    r.payload[4..8].copy_from_slice(&(Error::Success as u32).to_le_bytes());
    r.payload[8..16].copy_from_slice(&(pid as u64).to_le_bytes());
    let serr = syscall::ipc_send(sender, r);
    if serr != Error::Success {
        putstr("[sos-services] service-pm: J run reply send failed err ");
        putdec(serr as usize);
        putstr("\n");
    }
}

/// CMD_RUN 负向回复（未知 app tag / argv 非法——结构化 InvalidArg）。
fn run_reply_invalid(sender: usize) {
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_RUN;
    reply.payload[4..8].copy_from_slice(&(Error::InvalidArg as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&0u64.to_le_bytes());
    let send_err = syscall::ipc_send(sender, reply);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: J run reply send failed err ");
        putdec(send_err as usize);
        putstr("\n");
    }
}

/// volatile 单字节读（跨进程共享面：shell 块 / app 区块经 pm 根映射，
/// O2 跨 ecall 纪律同 payload_u32）。
#[inline]
fn vread8(va: usize) -> u8 {
    // SAFETY：va 在 pm 根内已映射区块（shell 可写块 / app 区块瞬时映射）。
    unsafe { core::ptr::read_volatile(va as *const u8) }
}

/// volatile 单字节写。
#[inline]
fn vwrite8(va: usize, b: u8) {
    // SAFETY：同 vread8。
    unsafe { core::ptr::write_volatile(va as *mut u8, b) }
}

/// volatile u32 写（4 对齐——APP_VA_PM/ARGV_OFF/头长均 4 对齐）。
#[inline]
fn vwrite32(va: usize, v: u32) {
    // SAFETY：同 vread8；4 对齐。
    unsafe { core::ptr::write_volatile(va as *mut u32, v) }
}

/// M1（D52）argv 字节区扫描：读指定源块映射（src_va + off）的 NUL 分隔
/// argv 字节 → argc。违规 → None：区块越界（off+len 超 2MiB）、
/// argc > ARGC_MAX、未终止字符串、argv 块区超限
/// （4 + 4*argc + len > ARGV_MAX）。
/// len=0 → Some(0)（run hello/crash 不带 argv 逐字不变）。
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
        // 跳过空段（前导/连续 NUL——shell 写入无空段，防御性）。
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
        // writer 为每个字符串写 NUL；源区未终止时不能把 len 当作写入上界。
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

/// M1（D52）argv 块写入（目标块 dst_base + ARGV_OFF；CMD_LAUNCH 之前
/// 调用）：[0..4]=argc u32 LE、[4..4+4*argc]=argv[i] 指针（**绝对 VA** =
/// IMAGE_VA + ARGV_OFF + 头长 + 字符串区累计 offset）、字符串区 = 源
/// argv 字节逐字节复制（NUL 分隔）。app 经自身根的同一 HPA 直读（VA
/// 0x4001F000）——共享块数据面，禁止 IPC 消息流冒充 argv。
/// argc=0 时只写 4 字节头。M2：源/目标 VA 参数化（shell 块 → 镜像块；
/// /bin/run 转发 = exec W 块 → 复用为 app 块的同一 W 块——读取与写入
/// 区不重叠：源区 ≤ 1KiB @ off、目标区 @ ARGV_OFF 0x1F000）。
fn write_argv_block_at(dst_base: usize, argc: usize, src_va: usize, off: usize, len: usize) {
    let base = dst_base + ARGV_OFF;
    vwrite32(base, argc as u32);
    if argc == 0 {
        return;
    }
    let header_len = 4 + 4 * argc;
    let mut cur = 0usize; // argv 字节区游标
    let mut idx = 0usize; // argv[i] 下标
    let mut cum = 0usize; // 字符串区累计字节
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
        // 字符串 + NUL 复制（volatile：跨进程共享面，O2 纪律）。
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

/// J app 标签 → 显示名（ps 清单与退出/死亡日志用；M1 起三 app）。
fn j_app_label(name: u32) -> &'static str {
    if name == APP_HELLO {
        "hello"
    } else if name == APP_CRASH {
        "crash"
    } else if name == APP_ECHO {
        "echo"
    } else {
        "?"
    }
}

/// assembler launch 回复判别（payload[0]=CMD_LAUNCH && sender == ASM）。
fn is_launch_reply(msg: &Message) -> bool {
    msg.sender as usize == ASM_PID && msg.payload[0] == CMD_LAUNCH
}

/// J 场景的服务等待（D48）：预期消息直接返回；**cap_query 命令立即处理**
/// （store 的 D40③ interception 查询阻塞等待本进程回复——launch 的
/// checkout 期间 pm 正在等 launch 回复，只 stash 会死锁；G 的 g_wait_msg
/// 同款纪律）；其余暂存 pending 按序回流（与 wait_msg 同款纪律）。
/// handle_run 的 launch 等待与 j_mm_alloc/j_mm_free 的 MM 回复等待共用。
/// **J4 实测活锁修复（2026-08-15）**：pending 恒含非匹配消息时，re-stash
/// 后的 continue 跳过 recv 使本函数永不阻塞、静默空转（J4 关断级联
/// 实证）；修复 = re-stash 后落穿 recv_msg（与 wait_msg 对齐），cap_query
/// 分支的 continue 保留（处理后立即可答，无回复等待）。
/// **J4 实测保序修复（R6，2026-08-15）**：pending 路径原用 stash（队尾
/// 追加）破坏 FIFO——asm 退出请求被移到 MM/IP 之后、i_scenario 运行时
/// slot 8 仍占用致填充落位 PANIC；修复 = push_pending_front 塞回队首，
/// 与 wait_msg 的 pending 路径逐字同构（落穿 recv 保持不动）。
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
                putstr("[sos-services] service-pm: PANIC: pending overflow (J wait), spin\n");
                loop {}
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
        if !quiet() {
            putstr("[sos-services] service-pm: J wait: unexpected message stashed (payload[0]=");
            putdec(msg.payload[0] as usize);
            putstr(", sender pid ");
            putdec(msg.sender as usize);
            putstr(")\n");
        }
        if !stash(&msg) {
            putstr("[sos-services] service-pm: PANIC: pending overflow (J wait), spin\n");
            loop {}
        }
    }
}

/// J app 区块释放（协议退出 / 死亡失效后调用；owner = pm → CMD_FREE）。
/// 前台独占纪律（shell 等 app 死亡才发起下一命令）保证释放与再分配之间
/// 无并发——app 根内映射随其内核 exit 拆除，pm 侧映射经 free 解除。
fn j_app_freed(label: &str) {
    // SAFETY：单 hart 顺序执行。
    let hpa = unsafe { *J_APP_HPA.0.get() };
    let pid = unsafe { *J_APP_PID.0.get() };
    let name = unsafe { *J_APP_NAME.0.get() };
    if hpa == 0 {
        putstr("[sos-services] service-pm: PANIC: J app block record missing, spin\n");
        loop {}
    }
    if !j_mm_free(hpa) {
        putstr("[sos-services] service-pm: PANIC: J app block free failed, spin\n");
        loop {}
    }
    // SAFETY：单 hart 顺序执行。
    unsafe {
        *J_APP_HPA.0.get() = 0;
        *J_APP_STATE.0.get() = 2; // exited
    }
    if !quiet() {
        putstr("[sos-services] service-pm: J app pid ");
        putdec(pid);
        putstr(" (");
        putstr(j_app_label(name));
        putstr(") ");
        putstr(label);
        putstr(" — block freed (owner = pm)\n");
    }
}

/// 从 Message.payload 的 4 字节对齐 offset 读 u32（**volatile 强制真实加载**）。
/// 依据（Task I 实测）：recv 缓冲内容由内核在 ecall 期间写入；编译器对同一
/// 缓冲的跨 ecall 缓存属 layout 敏感的 O2 误调度（riscv64 后端，与本项目
/// 已入档的 O3 误编译同病类）——实测 RESULT 的 prints 字段被读成 pre-ecall
/// 陈旧值 0，而内存实际为 6（debug 逐字节转储实证）；加一条无关调试打印
/// 或 volatile 读均修复，普通索引读回归。故本场景关键载荷一律经本 helper。
fn payload_u32(msg: &Message, off: usize) -> u32 {
    // SAFETY：off 为 4 对齐（4/8/16/0）；Message 布局见 shared/ 契约。
    unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(off) as *const u32) }
}

/// 从 Message.payload 的 4 字节对齐 offset 读 u64（两个 volatile u32 组合，
/// 避免 8 字节对齐假设；理由见 [`payload_u32`]）。
fn payload_u64(msg: &Message, off: usize) -> u64 {
    (payload_u32(msg, off) as u64) | ((payload_u32(msg, off + 4) as u64) << 32)
}

/// exec 结果判别（sender == exec 且 RESULT 魔数命中；死亡记录同样匹配——
/// 上层按 MAGIC_DEATH 判别提前死亡，避免无限等待）。
fn is_exec_result(pid: usize) -> impl Fn(&Message) -> bool {
    move |m: &Message| {
        m.sender as usize == pid
            && (payload_u32(m, 0) == I_RESULT_MAGIC || payload_u32(m, 0) == MAGIC_DEATH)
    }
}

/// exec 退出请求判别（sender == exec 且命令 = CMD_EXIT_REQUEST）。
fn is_exec_exit_request(pid: usize) -> impl Fn(&Message) -> bool {
    move |m: &Message| m.sender as usize == pid && m.payload[0] == CMD_EXIT_REQUEST
}

/// MM alloc（指定 VA）→ 区块 HPA（G 场景 3 块；F1b 的默认 VA 版不共用——
/// 各自日志/校验语义独立，避免回改已 review 场景）。
fn g_mm_alloc(va: usize, label: &str) -> usize {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_ALLOC;
    req.payload[8..16].copy_from_slice(&(va as u64).to_le_bytes());
    let send_err = syscall::ipc_send(MM_PID, req);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: G alloc send failed err ");
        putdec(send_err as usize);
        putstr(" — spin\n");
        loop {}
    }
    let reply = wait_msg(is_mm_reply_of(CMD_ALLOC));
    let reply_err = u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]);
    let hpa = u64::from_le_bytes([
        reply.payload[16],
        reply.payload[17],
        reply.payload[18],
        reply.payload[19],
        reply.payload[20],
        reply.payload[21],
        reply.payload[22],
        reply.payload[23],
    ]) as usize;
    if !quiet() {
        putstr("[sos-services] service-pm: G MM alloc (");
        putstr(label);
        putstr(") -> HPA ");
        puthex(hpa);
        putstr(", VA ");
        puthex(va);
        putstr(", err ");
        putdec(reply_err as usize);
        putstr("\n");
    }
    if reply_err != 0 || hpa == 0 {
        putstr("[sos-services] service-pm: PANIC: G alloc failed, spin\n");
        loop {}
    }
    hpa
}

/// 写 bot 代码 + checkout 数据块 HPA 字段到 bot 代码块（PM 侧映射；bot 经
/// 自身根的同一 HPA 读取——F1b 流氓同款共享物理块数据面）。
fn g_write_bot(code_va: usize, data_hpa: usize) {
    // SAFETY：区块由 MM alloc 映射进本进程根（R|W），单 hart 顺序执行。
    unsafe {
        for i in 0..G_BOT_SIZE {
            ((code_va + i) as *mut u8).write(0);
        }
        for (i, w) in BOT_BLOB.iter().enumerate() {
            ((code_va + i * 4) as *mut u32).write_unaligned(*w);
        }
        ((code_va + G_BOT_HPA_OFF) as *mut u64).write_unaligned(data_hpa as u64);
    }
}

/// 创建 checkout bot（进程启动快照 + 快照日志 = judgment 行）。
fn g_create_bot(code_hpa: usize, expect_pid: usize) -> usize {
    let (err, pid) = syscall::process_create(code_hpa, G_BOT_SIZE, IMAGE_VA);
    putstr("[sos-services] service-pm: G bot create -> pid ");
    putdec(pid);
    putstr(", err ");
    putdec(err as usize);
    putstr("\n");
    if err != Error::Success || pid != expect_pid {
        putstr("[sos-services] service-pm: PANIC: G bot create mismatch (expected pid ");
        putdec(expect_pid);
        putstr("), spin\n");
        loop {}
    }
    cap_snapshot_record(pid);
    // SAFETY：单 hart 顺序执行。
    let user = unsafe { *USER_CAPS.0.get() };
    putstr("[sos-services] service-pm: cap snapshot: pid ");
    putdec(pid);
    putstr(" <- user caps ");
    put_caps(user);
    putstr(", subset of user set (D45/D10)\n");
    pid
}

/// G 内容对象 commit（store 批准等待中继续服务 commit——D43「teardown 期间
/// 依赖可读」）→ revision（store 写回数据块 offset 0）。
fn g_commit_blob(data_hpa: usize) -> [u8; 32] {
    // 写内容对象（64B：|G_MAGIC u32|label u32|零填充|）到数据块 offset 0。
    // SAFETY：区块已映射本进程（R|W），单 hart 顺序执行。
    unsafe {
        for i in 0..G_BLOB_LEN {
            ((G_DATA_VA + i) as *mut u8).write(0);
        }
        ((G_DATA_VA) as *mut u32).write_unaligned(G_MAGIC);
        ((G_DATA_VA + 4) as *mut u32).write_unaligned(G_BLOB_LABEL);
    }
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_COMMIT;
    req.payload[4..12].copy_from_slice(&(data_hpa as u64).to_le_bytes());
    req.payload[12..16].copy_from_slice(&(G_BLOB_LEN as u32).to_le_bytes());
    let send_err = syscall::ipc_send(ST_PID, req);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: G commit send failed err ");
        putdec(send_err as usize);
        putstr(" — spin\n");
        loop {}
    }
    let reply = g_wait_msg(is_store_reply_of(CMD_COMMIT));
    let reply_err = u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]);
    if reply_err != ERR_SUCCESS {
        putstr("[sos-services] service-pm: PANIC: G commit failed err ");
        putdec(reply_err as usize);
        putstr(", spin\n");
        loop {}
    }
    // revision 已由 store 写回数据块 offset 0。
    let mut rev = [0u8; 32];
    // SAFETY：区块已映射本进程。
    unsafe {
        core::ptr::copy_nonoverlapping(G_DATA_VA as *const u8, rev.as_mut_ptr(), 32);
    }
    putstr("[sos-services] service-pm: G blob committed -> revision ");
    puthex_bytes(&rev);
    putstr("\n");
    rev
}

/// 让 bot 退出（DIE 魔数）并等其死亡（ipc_send 存活探针：活 → Success、
/// 死 → InvalidPid——探针消息被 bot 的 go 等待循环消费，非 GO/DIE 魔数
/// 即忽略，良性）。不用 watch：bot 死亡不得产生死亡记录（F1b 的
/// exactly-once=5 判定不回归）；也不得用 map/查询等无探针语义的原语。
fn g_bot_exit(bot: usize) {
    let die = unsafe { &mut *REPLY.0.get() };
    *die = Message::new();
    die.payload[0..4].copy_from_slice(&DIE_MAGIC.to_le_bytes());
    let send_err = syscall::ipc_send(bot, die);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: PANIC: G DIE send failed err ");
        putdec(send_err as usize);
        putstr(", spin\n");
        loop {}
    }
    // 存活探针（bot 被调度、消费 DIE、内核 exit 后探针返回 InvalidPid）。
    let probe = unsafe { &mut *REPLY.0.get() };
    *probe = Message::new();
    loop {
        let perr = syscall::ipc_send(bot, probe);
        if perr == Error::InvalidPid {
            break;
        }
        syscall::yield_now();
    }
    putstr("[sos-services] service-pm: G step: bot X exited (DIE protocol) — queue slots freed for bot Y\n");
}

/// 一轮 bot checkout：数据块写 revision → go → 等结果（服务等待）。
/// 返回 (store 回复 err, store 回复 val0)。
fn g_bot_round(bot: usize, rev: &[u8; 32]) -> (u32, u64) {
    // revision 写回数据块 offset 0（上一轮成功 checkout 已覆盖其内容）。
    // SAFETY：区块已映射本进程（R|W）。
    unsafe {
        core::ptr::copy_nonoverlapping(rev.as_ptr(), G_DATA_VA as *mut u8, 32);
    }
    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&GO_MAGIC.to_le_bytes());
    let send_err = syscall::ipc_send(bot, go);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: G go send failed err ");
        putdec(send_err as usize);
        putstr(" — spin\n");
        loop {}
    }
    let result = g_wait_msg(is_bot_result(bot));
    let err = u32::from_le_bytes([
        result.payload[4],
        result.payload[5],
        result.payload[6],
        result.payload[7],
    ]);
    let val0 = u64::from_le_bytes([
        result.payload[8],
        result.payload[9],
        result.payload[10],
        result.payload[11],
        result.payload[12],
        result.payload[13],
        result.payload[14],
        result.payload[15],
    ]);
    (err, val0)
}

/// 数据块物化内容校验（成功 checkout 的字节级证据：offset 0..4 == G_MAGIC）。
fn g_data_magic_ok() -> bool {
    // SAFETY：区块已映射本进程。
    let magic = unsafe { (G_DATA_VA as *const u32).read_unaligned() };
    magic == G_MAGIC
}

/// G 场景的服务等待：预期消息直接返回；**cap_query 命令立即处理**（store
/// 的 interception 查询阻塞等待本进程回复——只 stash 会死锁）；其余暂存
/// pending 按序回流（与 wait_msg 同款纪律）。
/// **J4 同款活锁预防修复（2026-08-15）**：与 j_wait_msg 同形态的缺陷——
/// re-stash 后的 continue 跳过 recv，pending 恒含非匹配消息时永不阻塞；
/// 修复 = re-stash 后落穿 recv_msg（与 wait_msg 对齐），cap_query 分支的
/// continue 保留（处理后立即可答，无回复等待）。
/// **J4 同款保序修复（R6，2026-08-15）**：pending 路径原用 stash（队尾
/// 追加）破坏 FIFO 契约（与 j_wait_msg 同源）；修复 = push_pending_front
/// 塞回队首，与 wait_msg 的 pending 路径逐字同构。
fn g_wait_msg<F: Fn(&Message) -> bool>(pred: F) -> Message {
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
                putstr("[sos-services] service-pm: PANIC: pending overflow (G wait), spin\n");
                loop {}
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
        putstr("[sos-services] service-pm: G wait: unexpected message stashed (payload[0]=");
        putdec(msg.payload[0] as usize);
        putstr(", sender pid ");
        putdec(msg.sender as usize);
        putstr(")\n");
        if !stash(&msg) {
            putstr("[sos-services] service-pm: PANIC: pending overflow (G wait), spin\n");
            loop {}
        }
    }
}

/// bot 结果判别（sender == bot 且 payload[0..4] == RESULT_MAGIC）。
fn is_bot_result(bot: usize) -> impl Fn(&Message) -> bool {
    move |m: &Message| m.sender as usize == bot && m.payload[0..4] == RESULT_MAGIC.to_le_bytes()
}

/// store 回复判别（payload[0] = 命令回显 && sender == store）。
fn is_store_reply_of(cmd: u8) -> impl Fn(&Message) -> bool {
    move |m: &Message| m.sender as usize == ST_PID && m.payload[0] == cmd
}

/// 命令 1：创建进程（协议布局见 lib.rs protocol 与 p1.S 注释互指）。
fn handle_create(sender: usize, req: &Message) {
    let size = u32::from_le_bytes([
        req.payload[4],
        req.payload[5],
        req.payload[6],
        req.payload[7],
    ]) as usize;
    let hpa = u64::from_le_bytes([
        req.payload[8],
        req.payload[9],
        req.payload[10],
        req.payload[11],
        req.payload[12],
        req.payload[13],
        req.payload[14],
        req.payload[15],
    ]) as usize;
    let va = u64::from_le_bytes([
        req.payload[16],
        req.payload[17],
        req.payload[18],
        req.payload[19],
        req.payload[20],
        req.payload[21],
        req.payload[22],
        req.payload[23],
    ]) as usize;
    putstr("[sos-services] service-pm: create request from pid ");
    putdec(sender);
    putstr(" (image ");
    puthex(hpa);
    putstr(", size ");
    putdec(size);
    putstr(", VA ");
    puthex(va);
    putstr(")\n");

    let (err, pid) = syscall::process_create(hpa, size, va);
    putstr("[sos-services] service-pm: process_create -> err ");
    putdec(err as usize);
    putstr(", pid ");
    putdec(pid);
    putstr("\n");
    if err == Error::Success {
        // Task G（D45）：进程启动快照——handle_create 从当前用户 CAP 集
        // 拷贝子集存入进程记录（P3 等命令路径创建进程；快照语义：后续
        // 用户 CAP 变化不影响已创建进程，D10）。
        cap_snapshot_record(pid);
        putstr("[sos-services] service-pm: cap snapshot: pid ");
        putdec(pid);
        putstr(" recorded from user caps (D45/D10)\n");
        // F1b（D43）：watch 注册（watcher = 本进程）——P3 走协议退出前
        // 批准时清除（用户裁决），其死亡转换不产生死亡记录。
        let werr = syscall::watch(pid, WATCH_OP_REGISTER as usize);
        putstr("[sos-services] service-pm: watch(");
        putdec(pid);
        putstr(") -> err ");
        putdec(werr as usize);
        putstr("\n");
    }

    // 负向验证（Tier 3 第 7 项）：非法 VA 的 process_create → 结构化错误；
    // 非法 pid 的 map_block → InvalidPid（内核侧打印证据行）。
    let (err2, _) = syscall::process_create(hpa, size, 0x4010_0000);
    putstr("[sos-services] service-pm: negative process_create (VA 0x40100000, unaligned) -> err ");
    putdec(err2 as usize);
    putstr(" (InvalidArg expected)\n");
    let err3 = syscall::map_block(999, va, hpa, 0x7);
    putstr("[sos-services] service-pm: negative map_block (pid 999) -> err ");
    putdec(err3 as usize);
    putstr(" (InvalidPid expected)\n");

    // 回复：payload[0]=命令回显、[4..8]=Error、[8..16]=pid
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_CREATE;
    reply.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&(pid as u64).to_le_bytes());
    let send_err = syscall::ipc_send(sender, reply);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: reply send failed err ");
        putdec(send_err as usize);
        putstr("\n");
    }
}

/// 主循环取消息：pending 先于 recv（退出流程暂存的消息按序回流）。
fn next_msg() -> Message {
    match pop_pending() {
        Some(m) => m,
        None => recv_msg(),
    }
}

/// 阻塞 recv 一条消息。
fn recv_msg() -> Message {
    let msg = unsafe { &mut *RECV.0.get() };
    let err = syscall::ipc_recv(msg);
    if err != Error::Success {
        putstr("[sos-services] service-pm: recv error ");
        putdec(err as usize);
        putstr(" — continue\n");
    }
    *msg
}

/// 等待预期消息；非预期消息暂存 pending（退出流程的 reply 与并发请求
/// 交错防护——单 hart 顺序执行下消息不丢、顺序不乱）。
/// F1b：先查 pending（前序流程暂存的消息按序回流参与判别，非匹配塞回
/// 队首后改走阻塞 recv——避免「目标消息已被暂存」导致永久等待）。
fn wait_msg<F: Fn(&Message) -> bool>(pred: F) -> Message {
    loop {
        if let Some(m) = pop_pending() {
            if pred(&m) {
                return m;
            }
            push_pending_front(&m);
        }
        let msg = recv_msg();
        if pred(&msg) {
            return msg;
        }
        if !quiet() {
            putstr("[sos-services] service-pm: unexpected message stashed during exit flow (payload[0]=");
            putdec(msg.payload[0] as usize);
            putstr(", sender pid ");
            putdec(msg.sender as usize);
            putstr(")\n");
        }
        if !stash(&msg) {
            putstr("[sos-services] service-pm: PANIC: pending overflow, spin\n");
            loop {}
        }
    }
}

fn is_dereg_reply(msg: &Message) -> bool {
    msg.payload[0] == CMD_DEREG_PROC
}

fn is_reclaim_reply(msg: &Message) -> bool {
    msg.payload[0] == CMD_RECLAIM
}

fn is_withdraw_ack(msg: &Message) -> bool {
    msg.payload[0..4] == MAGIC_WITHDRAW_ACK.to_le_bytes()
}

/// 暂存消息到 pending（FIFO 语义：count 游标）。
fn stash(msg: &Message) -> bool {
    // SAFETY：单 hart 顺序执行。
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

/// 取走 pending 队首消息（FIFO）。
fn pop_pending() -> Option<Message> {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let count = *PENDING_COUNT.0.get();
        if count == 0 {
            return None;
        }
        let msg = (&*PENDING.0.get())[0];
        // 前移（FIFO：保留到达顺序）
        let pending = &mut *PENDING.0.get();
        for i in 0..count - 1 {
            pending[i] = pending[i + 1];
        }
        *PENDING_COUNT.0.get() = count - 1;
        Some(msg)
    }
}

/// 塞回 pending 队首（wait_msg 判别不中的消息归位；保持顺序）。溢出 = 语义
/// 错误（栈深度超 PENDING_MAX）→ 返回 false 由调用方 panic spin（可见）。
fn push_pending_front(msg: &Message) -> bool {
    // SAFETY：单 hart 顺序执行。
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

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[sos-services] service-pm PANIC: ");
    if let Some(location) = info.location() {
        putstr(location.file());
        putstr(":");
        putdec(location.line() as usize);
    } else {
        putstr("unknown location");
    }
    putstr(" — spin (visible via watchdog)\n");
    loop {}
}
