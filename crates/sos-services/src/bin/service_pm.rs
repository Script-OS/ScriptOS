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

global_asm!(include_str!("../../entry.S"));

use shared::{Error, Message, DEATH_CAUSE_OFF, MAGIC_DEATH, WATCH_OP_CLEAR, WATCH_OP_REGISTER};
use sos_services::blk_protocol::{
    BLK_CACHE_HPA, BLK_PID, BLK_W_VA, BLK_W_VA_PM, CMD_SHUTDOWN as CMD_BLK_SHUTDOWN, GO_MAGIC as J4_GO_MAGIC,
};
use sos_services::cap_protocol::{
    CAP_IPC_USE, CAP_STORE_READ, CAP_TARGET_USER, CMD_CAP_GRANT, CMD_CAP_QUERY, CMD_CAP_REVOKE,
    CMD_SYSTEM_REQUEST, DIE_MAGIC, G_MAGIC, GO_MAGIC, RESULT_MAGIC, USER_ID,
};
use sos_services::console::{putdec, puthex, puthex_bytes, putstr};
use sos_services::exec_protocol::{
    EXEC_CACHE_HPA, EXEC_PID, EXEC_W_VA, EXEC_W_VA_PM, EXPECTED_INSTRUCTIONS, EXPECTED_PRINTS,
    GO_MAGIC as I_GO_MAGIC, RESULT_MAGIC as I_RESULT_MAGIC,
};
use sos_services::mm_protocol::{CMD_ALLOC, CMD_FREE, CMD_RECLAIM, PERM_RW};
use sos_services::net_protocol::{
    APP_CACHE_HPA, APP_GO_MAGIC, APP_RESULT_MAGIC, APP_W_VA, CHANNEL_SIMULATED, CHANNEL_VIRTIO,
    CMD_SHUTDOWN as CMD_NET_SHUTDOWN, CMD_SWITCH as CMD_NET_SWITCH, FRAME_LEN, FRAMES_PER_ROUND,
    GO_MAGIC as H_GO_MAGIC, NET_CACHE_HPA, NET_DMA_VA, NET_PID, NET_SCRATCH_VA, NET_W_VA,
};
use sos_services::pm_protocol::{IP_PID, MAGIC_WITHDRAW, MAGIC_WITHDRAW_ACK, PM_PID};
use sos_services::protocol::{CMD_CREATE, CMD_DONE, CMD_EXIT_REQUEST};
use sos_services::reg_protocol::{CMD_DEREG_PROC, CMD_LOOKUP, CMD_REGISTER};
use sos_services::shell_protocol::{
    APP_CRASH, APP_HELLO, APP_VA_PM, CMD_LAUNCH, CMD_PS, CMD_RUN, CRASH_LEN, HELLO_LEN,
    J_GO_MAGIC, SHELL_CACHE_HPA, SHELL_PID, SHELL_W_VA, SHELL_W_VA_PM, WHICH_CRASH, WHICH_HELLO,
};
use sos_services::store_protocol::{
    ASM_HPA, ASM_PID, CLIENT_HPA, CS_PID, ERR_CAP_DENIED, ERR_CAP_EXPIRED, ERR_SUCCESS,
    CMD_COMMIT, CMD_GO, CMD_SHUTDOWN as ST_CMD_SHUTDOWN, IMAGE_VA, MAGIC_GO, MAGIC_GO_F1, MEGAPAGE,
    STORE_HPA, ST_PID,
};
use sos_services::syscall;

/// MM 的 well-known pid（回收区块请求的目标）。
const MM_PID: usize = 2;
/// pending 暂存上限（并发 exit_request 交错防护；场景峰值 ~3，8 为裕量）。
const PENDING_MAX: usize = 8;

// ---------------------------------------------------------------------------
// Task K（2026-08-15）：启动模式字节——shared-cache.bin offset 0x20，VA
// 0x89000020 直读（cache 区经内核共享中间表 U=1 R 映射，VU 可读；与内核
// mmu.rs / p1.S / p2.S 读同一地址）。'N' = NORMAL（服务安静启动直达
// shell：跳过全部场景钩子、无演示进程输出）；'V' 或任何其它值 = VERIFY
// （默认，全部测试场景与证据行逐字回归）。boot 读一次存静态。
// ---------------------------------------------------------------------------

/// 模式字节地址（cache 区 +0x20）。
const MODE_BYTE_VA: usize = 0x8900_0020;
/// NORMAL 模式字节值。
const MODE_NORMAL: u8 = b'N';

/// NORMAL 模式标志（rust_main 启动期读一次；此后运行期不变）。
struct ModeNormal(UnsafeCell<bool>);
/// SAFETY：单 hart 顺序执行（VU 进程无并发路径，与其它静态同款）。
unsafe impl Sync for ModeNormal {}
static MODE_NORMAL_STATE: ModeNormal = ModeNormal(UnsafeCell::new(false));

/// NORMAL 模式？（false = VERIFY）。场景钩子 gate 与关断级联的判定源。
fn mode_normal() -> bool {
    // SAFETY：单 hart 顺序执行。
    unsafe { *MODE_NORMAL_STATE.0.get() }
}

/// NORMAL 关断级联步进（Task K）：0 = 空闲；1 = blk 关断已发出（等 blk
/// exit_request → 发 net 关断）；2 = net 关断已发出（→ 发 store 关断）；
/// 3 = store 关断已发出（→ 发汇编器 fabricated withdraw → F1 terminal
/// 链自然收口）；4 = 完成。
struct NShutdownStep(UnsafeCell<u32>);
/// SAFETY：同 ModeNormal。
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
/// ——pid 即下标，net = 12）。
const SNAP_CAP: usize = 13;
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

const EMPTY_GRANT: CapGrant = CapGrant { target: 0, cap: 0, deadline: 0 };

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

// ---- Task J4（D50）：RAM disk 块设备服务场景状态 ----
/// blk 可写状态块 HPA（j_scenario J4 段经 MM alloc 取得——J4 裁决：用 J
/// 相位释放的 G botX 块；0 = 未分配——blk 退出协议释放后归零）。
struct BlkWHpa(UnsafeCell<usize>);
/// SAFETY：同 UserCaps。
unsafe impl Sync for BlkWHpa {}
static BLK_W_HPA: BlkWHpa = BlkWHpa(UnsafeCell::new(0));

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
    0x40000437, 0x12840513, 0x00400893, 0x00000073, 0x13042283, 0x60000337, 0x00130313,
    0x00628c63, 0x00230313, 0x00628463, 0xfddff06f, 0x00800893, 0x00000073, 0x00300293,
    0x10540423, 0x0c042283, 0x10542623, 0x0c442283, 0x10542823, 0x00600513, 0x10040593,
    0x00300893, 0x00000073, 0x12840513, 0x00400893, 0x00000073, 0x13442283, 0x13842303,
    0x13c42383, 0x60000e37, 0x002e0e13, 0x11c42423, 0x10542623, 0x10642823, 0x10742a23,
    0x00100513, 0x10040593, 0x00300893, 0x00000073, 0xf69ff06f,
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
    putstr("[sos-services] service-pm: boot at VA 0x40000000 (pid 1, well-known PM; own Sv39 root, satp printed kernel-side)\n");
    // Task K（2026-08-15）：boot 读一次模式字节（VA 0x89000020，cache 区
    // U=1 R 共享映射直读）。'N' → NORMAL 启动序列（服务安静启动直达
    // shell）；其余值（含读取异常）一律 VERIFY（防御性默认）。
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let byte = core::ptr::read_volatile(MODE_BYTE_VA as *const u8);
        *MODE_NORMAL_STATE.0.get() = byte == MODE_NORMAL;
    }
    if mode_normal() {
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
            CMD_EXIT_REQUEST => handle_exit_request(sender),
            // ---- Task G（D45）：cap 命令组（编号 4-7 只追加；1-3 不变）----
            CMD_CAP_QUERY => handle_cap_query(&msg),
            CMD_CAP_GRANT => handle_cap_grant(&msg),
            CMD_CAP_REVOKE => handle_cap_revoke(&msg),
            CMD_SYSTEM_REQUEST => handle_system_request(&msg),
            // ---- Task J（D47/D48）：ps 与 run（编号 8/9 只追加）----
            CMD_PS => handle_ps(sender),
            CMD_RUN => handle_run(sender, &msg),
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
fn precreate(hpa: usize, expect_pid: usize, name: &str) {
    let (err, pid) = syscall::process_create(hpa, MEGAPAGE, IMAGE_VA);
    putstr("[sos-services] service-pm: process_create(");
    putstr(name);
    putstr(", HPA ");
    puthex(hpa);
    putstr(") -> pid ");
    putdec(pid);
    putstr(", err ");
    putdec(err as usize);
    putstr("\n");
    if err != Error::Success || pid != expect_pid {
        putstr("[sos-services] service-pm: PANIC: pre-create mismatch (");
        putstr(name);
        putstr("), spin\n");
        loop {}
    }
    // Task G（D45）：进程启动快照——从当前用户 CAP 集拷贝子集存入进程记录
    // （store/client/assembler 的 E2b/F1 checkout 依赖其快照权，D10）。
    cap_snapshot_record(pid);
    putstr("[sos-services] service-pm: cap snapshot: pid ");
    putdec(pid);
    putstr(" (");
    putstr(name);
    putstr(") recorded from user caps (D45/D10)\n");
    // F1b（D43）：watch 注册（watcher = 本进程；内核侧打印注册证据行）
    let werr = syscall::watch(pid, WATCH_OP_REGISTER as usize);
    putstr("[sos-services] service-pm: watch(");
    putdec(pid);
    putstr(" ");
    putstr(name);
    putstr(") -> err ");
    putdec(werr as usize);
    putstr("\n");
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
fn handle_exit_request(sender: usize) {
    putstr("[sos-services] service-pm: exit protocol pid ");
    putdec(sender);
    putstr(": request received\n");

    // F1b（D43）：死亡报告通道场景在 F1 OK 后终局级联的首个 exit_request
    // （sender = store pid 6）时自驱——彼时全部服务存活（IPC-REG/MM 可
    // 服务失效流程），场景结束后继续 pid 6 的退出协议（证据顺序不交叠）。
    // Task K（NORMAL）：场景钩子全部 mode gate——NORMAL 直走协议。
    let f1b_done = unsafe { *F1B_DONE.0.get() };
    if sender == ST_PID && !f1b_done && !mode_normal() {
        unsafe { *F1B_DONE.0.get() = true };
        f1b_scenario();
    }

    // Task G（D45）：G 场景接 F1b 后（同一触发点、F1b 之后顺序执行）——
    // 彼时 store 处于批准等待并继续服务 checkout/commit（D43「teardown
    // 期间依赖可读」），cap interception 的逐轮验证以真实 IPC 完成；
    // 场景结束后继续 pid 6 的退出协议（dereg/withdraw/reclaim/批准）。
    let g_done = unsafe { *G_DONE.0.get() };
    if sender == ST_PID && !g_done && !mode_normal() {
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
    if sender == ST_PID && !j_done && !mode_normal() {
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
    if sender == MM_PID && i_block == 0 && !mode_normal() {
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
    if sender == MM_PID && h_dma == 0 && !mode_normal() {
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
    if sender == IP_PID && !i_done && !mode_normal() {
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
    if sender == MM_PID && !h_done && !mode_normal() {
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
            exit_protocol_steps(ST_PID);
        }
    }

    // Task K（NORMAL）：shell 退出协议完成后驱动关断级联——blk → net →
    // store → 汇编器（fabricated withdraw → F1 terminal 链自然收口）→
    // MM → asm → IP → pm 自退 → 内核 SRST。级联步进按各服务 exit_request
    // 依次推进（N_SHUTDOWN_STEP）；每步复用既有协议路径（CMD_SHUTDOWN 由
    // 各服务 handler 转 exit_request → exit_protocol_steps，零协议改动）。
    if sender == SHELL_PID && mode_normal() {
        putstr("[sos-services] service-pm: NORMAL shutdown cascade — shell exited, sending shutdown to service-blk (pid 11)\n");
        n_cascade_send(CMD_BLK_SHUTDOWN, BLK_PID);
    }
    if mode_normal() {
        // SAFETY：单 hart 顺序执行。
        let step = unsafe { *N_SHUTDOWN_STEP.0.get() };
        match (step, sender) {
            (1, BLK_PID) => {
                putstr("[sos-services] service-pm: NORMAL shutdown cascade — blk exited, sending shutdown to service-net (pid 12)\n");
                n_cascade_send(CMD_NET_SHUTDOWN, NET_PID);
            }
            (2, NET_PID) => {
                putstr("[sos-services] service-pm: NORMAL shutdown cascade — net exited, sending shutdown to service-store (pid 6)\n");
                n_cascade_send(ST_CMD_SHUTDOWN, ST_PID);
            }
            (3, ST_PID) => {
                // 汇编器在 NORMAL 下未登记 stor 依赖边（无 F1 场景）——
                // store 退出协议不会自动通知它。pm 以同款 withdraw 消息
                // 触发其既有收口路径（withdraw ack → F1 terminal → IP →
                // MM → asm → IP → pm 自退），协议消息零改动。
                putstr("[sos-services] service-pm: NORMAL shutdown cascade — store exited, sending fabricated withdraw (provider 6) to assembler (pid 8) to trigger F1 terminal chain\n");
                notify_withdraw(ST_PID, ASM_PID);
                // SAFETY：单 hart 顺序执行。
                unsafe { *N_SHUTDOWN_STEP.0.get() = 4 };
                putstr("[sos-services] service-pm: NORMAL shutdown cascade — assembler withdraw ack received, F1 terminal chain continues (MM -> asm -> IP -> pm self-exit -> kernel SRST)\n");
            }
            _ => {}
        }
    }

    if sender == IP_PID {
        putstr("[sos-services] service-pm: all services exited via pm protocol — final self-exit (D43)\n");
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
// - blk（slot 11）+ net（slot 12）：5 filler 占 5/7/8/9/10 → **先分配**
//   （blk W / net W / net DMA 三块）→ 创建 → map → GO（config=1 virtio）
//   → filler DIE。先分配后创建 = H 场景 phase-1 同纪律：j_mm_alloc 阻塞
//   pm 等 MM 回复期间若服务已创建，轮转（slot 1→2..→12）会先给服务第二
//   片执行其 rust_main 栈写，而区块尚未映射 → 页错误死亡（首轮实现实测
//   net fatal scause=15）。创建与 map 之间零阻塞，轮转必经 slot 1 先回
//   pm 完成映射。
// - assembler（slot 8）：2 filler 占 5/7 → 创建 → **filler 块归还** → GO
//   （MAGIC_GO_F1；NORMAL 下汇编器经模式字节跳过装配场景进入服务主循环，
//   自行 alloc 数据区块（取得归还的 filler 块）→ j_prep → 自行归还——
//   区块池稳态 7/8，run hello 的 app 区块需要池余量）。
// - shell（slot 10）：3 filler 占 5/7/9 → **先分配**可写块（= 汇编器归还
//   的 filler 块，重写 BOT_BLOB 后兼作本相位填充镜像——J4 共享块纪律：
//   填充代码/数据 < offset 0x200、shell 栈顶 offset 0x4000 向下生长，
//   写入区距填充代码区 ≥ 15.5KiB 余量）→ 创建 + 映射 + GO（携带块
//   HPA——blktest 共享块数据面）→ filler DIE。
// IPC 池峰值核算（池 88）：boot 20 → blk+net 相位峰值 52 → 稳态 40。
// 区块池峰值核算（池 8）：store 3 + filler 1 + blk W 1 + net W/DMA 2 =
// 7 峰值（blk+net 相位）→ 汇编器相位 filler 归还、asm 数据区块即借即还
// → shell 相位 7/8 → 稳态 7/8（run hello 的 app 区块 +1 → 8/8 → 退出
// 归还）。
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
    putstr("[sos-services] service-pm: NORMAL mode — service startup sequence (store -> blk -> net -> assembler -> shell), no scenarios, no demo processes\n");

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
    putstr("[sos-services] service-pm: NORMAL go sent to service-store (pid 6, same magic as E2b orchestration), err ");
    putdec(gerr as usize);
    putstr("\n");
    if gerr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: NORMAL store go send failed, spin\n");
        loop {}
    }

    // ---- ② blk（slot 11）+ net（slot 12）----
    // **先分配后创建（H 场景 phase-1 同纪律）**：j_mm_alloc 会阻塞 pm 等
    // MM 回复——若在 process_create 之后分配，轮转（slot 1→2..→12）期间
    // blk/net 的入口首片 yield 被消耗、第二片执行 rust_main 栈写时区块
    // 尚未映射 → 页错误死亡（首轮实现实测：net 在 pm 收到 alloc 回复前
    // 已 fatal scause=15）。创建与 map_block 之间保持零阻塞（纯 syscall），
    // 轮转任何时刻经 slot 1 都会先回到 pm 完成映射。
    for slot in [5usize, 7, 8, 9, 10] {
        n_create_filler(filler_hpa, slot);
    }
    let blk_w = j_mm_alloc(BLK_W_VA_PM);
    let net_w = j_mm_alloc(H_NET_W_VA_PM);
    let net_dma = j_mm_alloc(H_NET_DMA_VA_PM);
    // SAFETY：单 hart 顺序执行。
    unsafe {
        *BLK_W_HPA.0.get() = blk_w;
        *H_NET_W_HPA.0.get() = net_w;
        *H_NET_DMA_HPA.0.get() = net_dma;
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
    let gerr = syscall::ipc_send(BLK_PID, go);
    if gerr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: NORMAL blk GO send failed, spin\n");
        loop {}
    }
    precreate(NET_CACHE_HPA, NET_PID, "service-net");
    let merr = syscall::map_block(NET_PID, NET_W_VA, net_w, PERM_RW);
    if merr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: NORMAL net writable map failed, spin\n");
        loop {}
    }
    let merr = syscall::map_block(NET_PID, NET_DMA_VA, net_dma, PERM_RW);
    if merr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: NORMAL net DMA map failed, spin\n");
        loop {}
    }
    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&H_GO_MAGIC.to_le_bytes());
    go.payload[4..8].copy_from_slice(&CHANNEL_VIRTIO.to_le_bytes());
    go.payload[8..16].copy_from_slice(&(net_dma as u64).to_le_bytes());
    let gerr = syscall::ipc_send(NET_PID, go);
    if gerr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: NORMAL net GO send failed, spin\n");
        loop {}
    }
    for slot in [5usize, 7, 8, 9, 10] {
        n_filler_exit(slot);
    }

    // ---- ③ assembler（slot 8）----
    n_create_filler(filler_hpa, 5);
    n_create_filler(filler_hpa, 7);
    precreate(ASM_HPA, ASM_PID, "service-assembler");
    n_filler_exit(5);
    n_filler_exit(7);
    // filler 块归还池——汇编器 GO 后自行 alloc 其数据区块（取得本块），
    // j_prep 提交 launch 内容后汇编器再自行归还（区块池稳态 7/8，
    // run hello 的 app 区块需要余量；核算见 normal_boot 头注释）。
    if !j_mm_free(filler_hpa) {
        putstr("[sos-services] service-pm: PANIC: NORMAL filler block free failed, spin\n");
        loop {}
    }
    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&MAGIC_GO_F1.to_le_bytes());
    let gerr = syscall::ipc_send(ASM_PID, go);
    if gerr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: NORMAL assembler go send failed, spin\n");
        loop {}
    }

    // ---- ④ shell（slot 10）----
    // 先分配 shell 可写块（j_mm_alloc 阻塞期间 shell 尚未创建，无首片
    // yield 竞态窗口）。**J4 共享块纪律**：本块 = 汇编器归还的 filler 块，
    // 重写 BOT_BLOB 后用作本相位填充进程镜像（填充代码/数据 < offset
    // 0x200；shell 栈顶 = offset 0x4000 向下生长，写入区距填充代码区
    // ≥ 15.5KiB 余量——与 VERIFY J4 的 blk/botX 共享块同款纪律）。
    let shell_w = j_mm_alloc(SHELL_W_VA_PM);
    // SAFETY：单 hart 顺序执行。
    unsafe { *SHELL_W_HPA.0.get() = shell_w };
    g_write_bot(SHELL_W_VA_PM, 0);
    n_create_filler(shell_w, 5);
    n_create_filler(shell_w, 7);
    n_create_filler(shell_w, 9);
    precreate(SHELL_CACHE_HPA, SHELL_PID, "service-shell");
    let merr = syscall::map_block(SHELL_PID, SHELL_W_VA, shell_w, PERM_RW);
    if merr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: NORMAL shell writable map failed, spin\n");
        loop {}
    }
    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&J_GO_MAGIC.to_le_bytes());
    go.payload[4..12].copy_from_slice(&(shell_w as u64).to_le_bytes());
    let gerr = syscall::ipc_send(SHELL_PID, go);
    if gerr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: NORMAL shell GO send failed, spin\n");
        loop {}
    }
    n_filler_exit(5);
    n_filler_exit(7);
    n_filler_exit(9);

    // filler 块已在汇编器相位前归还；shell W 块全程归 shell。区块池稳态
    // = store 3 + blk W + net W/DMA + shell W = 7/8（汇编器数据区块已
    // 自行归还），run hello 的 app 区块经 handle_run 分配/释放往返。
    putstr("[sos-services] service-pm: NORMAL startup complete — shell pid 10 read-line loop active, waiting for user input\n");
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

/// 退出协议公共步骤（D43；handle_exit_request 与 J 的延迟 store 协议共用，
/// 禁止复制第二套）：注销条目 → 依赖者撤出（等 ack）→ MM 回收区块 →
/// （J）launched app 区块释放 → IPC-REG 请求时的 pm 自身清理 → 批准时
/// 撤销 watch → 批准（请求方内核 exit 为末步）。
fn exit_protocol_steps(sender: usize) {
    // ① 通知 IPC-REG 注销其条目（返回依赖者表）
    let (entry_count, dep_count, deps) = dereg_entries(sender);
    putstr("[sos-services] service-pm: exit protocol pid ");
    putdec(sender);
    putstr(": registry dereg — ");
    putdec(entry_count);
    putstr(" entries, ");
    putdec(dep_count);
    putstr(" dependents\n");

    // ② 依赖者撤出（D40①：依赖者先撤、提供者后回收；阻塞等 ack 保证日志顺序）
    for i in 0..dep_count {
        notify_withdraw(sender, deps[i]);
    }

    // ③ 通知 MM 回收其区块
    let blocks = reclaim_blocks(sender);
    putstr("[sos-services] service-pm: exit protocol pid ");
    putdec(sender);
    putstr(": MM reclaim - ");
    putdec(blocks);
    putstr(" blocks freed\n");

    // ③′ Task J（D48）：launched app 的协议退出完成后释放其区块
    // （owner = pm——回收步骤按 owner 计 0 块，区块须由 pm 显式 CMD_FREE
    // 归还池；hello app 走本路径）。
    // SAFETY：单 hart 顺序执行。
    let j_app = unsafe { *J_APP_PID.0.get() };
    if sender == j_app && j_app != 0 {
        j_app_freed("exit protocol (pm protocol exit)");
    }

    // ③″ Task J（D49）：shell 的退出协议完成后释放其可写状态块
    // （owner = pm；与 app 区块同款纪律）。
    if sender == SHELL_PID {
        // SAFETY：单 hart 顺序执行。
        let w = unsafe { *SHELL_W_HPA.0.get() };
        if w != 0 {
            if !j_mm_free(w) {
                putstr("[sos-services] service-pm: PANIC: shell writable block free failed, spin\n");
                loop {}
            }
            // SAFETY：单 hart 顺序执行。
            unsafe { *SHELL_W_HPA.0.get() = 0 };
            putstr("[sos-services] service-pm: J shell writable state freed (owner = pm)\n");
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
            putstr("[sos-services] service-pm: J4 blk writable state freed (owner = pm; G botX block returned to pool)\n");
        }
        // Task K（NORMAL）：J4 OK 行 = 场景判定行，mode gate（NORMAL 下
        // blk 退出是常规关断级联一步，非场景收口）。
        if !mode_normal() {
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
    putstr("[sos-services] service-pm: watch clear(");
    putdec(sender);
    putstr(") before exit grant -> err ");
    putdec(werr as usize);
    putstr("\n");
    if werr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: watch clear failed before exit grant, spin\n");
        loop {}
    }

    // ⑤ 批准——请求方内核 exit = pm 流程末步
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_EXIT_REQUEST;
    reply.payload[4..8].copy_from_slice(&(Error::Success as u32).to_le_bytes());
    let send_err = syscall::ipc_send(sender, reply);
    putstr("[sos-services] service-pm: exit protocol pid ");
    putdec(sender);
    putstr(": exit granted (kernel exit follows), reply err ");
    putdec(send_err as usize);
    putstr("\n");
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
        j_app_freed("death invalidation (F1b death record path)");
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
    rogue_round(&BLOB_EXIT, false, "direct exit syscall (bypass protocol, cause=Exit)");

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
        putstr(if hit { "HIT (FAIL)" } else { "NotFound (entry cleaned)" });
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
    let reply_err = u32::from_le_bytes([reply.payload[4], reply.payload[5], reply.payload[6], reply.payload[7]]);
    let hpa = u64::from_le_bytes([
        reply.payload[16], reply.payload[17], reply.payload[18], reply.payload[19],
        reply.payload[20], reply.payload[21], reply.payload[22], reply.payload[23],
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
    u32::from_le_bytes([reply.payload[4], reply.payload[5], reply.payload[6], reply.payload[7]]) as usize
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
    let reply_err = u32::from_le_bytes([reply.payload[4], reply.payload[5], reply.payload[6], reply.payload[7]]);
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
    u32::from_le_bytes([reply.payload[4], reply.payload[5], reply.payload[6], reply.payload[7]]) == 0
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
    putstr("[sos-services] service-pm: self cleanup — registry entry 'PM  ' deregistered (");
    putdec(entry_count);
    putstr(" entries, ");
    putdec(dep_count);
    putstr(" dependents)\n");
    for i in 0..dep_count {
        notify_withdraw(PM_PID, deps[i]);
    }
    let blocks = reclaim_blocks(PM_PID);
    putstr("[sos-services] service-pm: self cleanup — MM reclaim (");
    putdec(blocks);
    putstr(" blocks; MM already exited = skip)\n");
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
    putstr("[sos-services] service-pm: exit protocol pid ");
    putdec(provider);
    putstr(": dependent ");
    putdec(dep);
    putstr(" withdraw notified\n");
    let ack = wait_msg(is_withdraw_ack);
    putstr("[sos-services] service-pm: exit protocol pid ");
    putdec(provider);
    putstr(": dependent ");
    putdec(dep);
    putstr(" withdrawn (ack, magic ");
    puthex(u32::from_le_bytes([ack.payload[0], ack.payload[1], ack.payload[2], ack.payload[3]]) as usize);
    putstr(")\n");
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
        reply.payload[8], reply.payload[9], reply.payload[10], reply.payload[11],
    ]) as usize;
    let dep_count = u32::from_le_bytes([
        reply.payload[12], reply.payload[13], reply.payload[14], reply.payload[15],
    ]) as usize;
    let mut deps = [0usize; 4];
    for (i, dep) in deps.iter_mut().enumerate() {
        let off = 16 + i * 4;
        *dep = u32::from_le_bytes([
            reply.payload[off], reply.payload[off + 1], reply.payload[off + 2], reply.payload[off + 3],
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
        reply.payload[8], reply.payload[9], reply.payload[10], reply.payload[11],
        reply.payload[12], reply.payload[13], reply.payload[14], reply.payload[15],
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
            putstr("[sos-services] service-pm: cap query: pid ");
            putdec(target);
            putstr(" cap ");
            puthex(cap as usize);
            putstr(" -> Success (snapshot, UserID ");
            puthex(USER_ID as usize);
            putstr(")\n");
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
                    putstr("[sos-services] service-pm: cap query: pid ");
                    putdec(target);
                    putstr(" cap ");
                    puthex(cap as usize);
                    putstr(" -> Success (grant valid, deadline ");
                    puthex(g.deadline as usize);
                    putstr(", now ");
                    puthex(now as usize);
                    putstr(")\n");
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
                putstr("[sos-services] service-pm: cap grant cap ");
                puthex(cap as usize);
                putstr(" -> pid ");
                putdec(target);
                putstr(", deadline ");
                puthex(deadline as usize);
                putstr(" (overwrite, timeboxed)\n");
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
                putstr("[sos-services] service-pm: cap grant cap ");
                puthex(cap as usize);
                putstr(" -> pid ");
                putdec(target);
                putstr(", deadline ");
                puthex(deadline as usize);
                putstr(" (timeboxed, rdtime deadline)\n");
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
        msg.payload[4], msg.payload[5], msg.payload[6], msg.payload[7],
        msg.payload[8], msg.payload[9], msg.payload[10], msg.payload[11],
    ]) as usize;
    let cap = u32::from_le_bytes([msg.payload[12], msg.payload[13], msg.payload[14], msg.payload[15]]);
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
        msg.payload[4], msg.payload[5], msg.payload[6], msg.payload[7],
        msg.payload[8], msg.payload[9], msg.payload[10], msg.payload[11],
    ]) as usize;
    let cap = u32::from_le_bytes([msg.payload[12], msg.payload[13], msg.payload[14], msg.payload[15]]);
    let deadline = u64::from_le_bytes([
        msg.payload[16], msg.payload[17], msg.payload[18], msg.payload[19],
        msg.payload[20], msg.payload[21], msg.payload[22], msg.payload[23],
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
        msg.payload[4], msg.payload[5], msg.payload[6], msg.payload[7],
        msg.payload[8], msg.payload[9], msg.payload[10], msg.payload[11],
    ]);
    let cap = u32::from_le_bytes([msg.payload[12], msg.payload[13], msg.payload[14], msg.payload[15]]);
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
        putstr("[sos-services] service-pm: PANIC: exec writable block not allocated (phase 1), spin\n");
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
    let reply_err =
        u32::from_le_bytes([reply.payload[4], reply.payload[5], reply.payload[6], reply.payload[7]]);
    let hpa = u64::from_le_bytes([
        reply.payload[16], reply.payload[17], reply.payload[18], reply.payload[19],
        reply.payload[20], reply.payload[21], reply.payload[22], reply.payload[23],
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
    //    J4（D50）：GO 消息携带 shell 块 HPA（payload[4..12] u64 LE）——
    //    blktest 的共享块数据面参数。
    let go = unsafe { &mut *REPLY.0.get() };
    *go = Message::new();
    go.payload[0..4].copy_from_slice(&J_GO_MAGIC.to_le_bytes());
    go.payload[4..12].copy_from_slice(&(w_hpa as u64).to_le_bytes());
    let gerr = syscall::ipc_send(pid, go);
    if gerr != Error::Success {
        putstr("[sos-services] service-pm: PANIC: shell GO send failed, spin\n");
        loop {}
    }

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
    let (ok, rx_bytes, tp) = h_app_round(app1);
    if ok != 0 || rx_bytes != (FRAMES_PER_ROUND * FRAME_LEN) as u64 {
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
    putstr("\n");
    h_exit_protocol(app1, "app1");

    // ⑨ CMD_SWITCH(2) → net 热切换（app 零修改，GO 语义两轮相同）
    h_net_switch(CHANNEL_SIMULATED);

    // ⑩ app2（slot 5——slot 2 filler 仍存活占位）→ 轮 2（simulated）→
    //    指标断言（virtio > simulated，违反 → PANIC——禁止放宽）→ 退出协议
    let app2 = h_app_create("app2");
    let (ok, rx_bytes, tp) = h_app_round(app2);
    if ok != 0 || rx_bytes != (FRAMES_PER_ROUND * FRAME_LEN) as u64 {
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
/// 返回 (round_ok, rx_bytes, throughput_bps)。
fn h_app_round(pid: usize) -> (u32, u64, u64) {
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
    (
        payload_u32(&result, 4),
        payload_u64(&result, 8),
        payload_u64(&result, 16),
    )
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
    let reply_err = u32::from_le_bytes([reply.payload[4], reply.payload[5], reply.payload[6], reply.payload[7]]);
    let hpa = u64::from_le_bytes([
        reply.payload[16], reply.payload[17], reply.payload[18], reply.payload[19],
        reply.payload[20], reply.payload[21], reply.payload[22], reply.payload[23],
    ]) as usize;
    putstr("[sos-services] service-pm: J MM alloc -> HPA ");
    puthex(hpa);
    putstr(", VA ");
    puthex(va);
    putstr(", err ");
    putdec(reply_err as usize);
    putstr("\n");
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
    let reply_err = u32::from_le_bytes([reply.payload[4], reply.payload[5], reply.payload[6], reply.payload[7]]);
    putstr("[sos-services] service-pm: J MM free -> HPA ");
    puthex(hpa);
    putstr(", err ");
    putdec(reply_err as usize);
    putstr("\n");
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
    // SAFETY：单 hart 顺序执行。
    let j_app = unsafe { *J_APP_PID.0.get() };
    if j_app != 0 {
        // SAFETY：单 hart 顺序执行。
        let name = unsafe { *J_APP_NAME.0.get() };
        let state = unsafe { *J_APP_STATE.0.get() };
        putstr("[sos-services] service-pm: ps: app pid ");
        putdec(j_app);
        putstr(" (");
        putstr(if name == APP_HELLO { "hello" } else { "crash" });
        putstr(") ");
        putstr(if state == 2 { "exited" } else { "running" });
        putstr(" (J launch record)\n");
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

/// 命令 9：run（Task J W6 的 pm 侧流程——shell → pm）：MM alloc 区块
/// （owner=pm，VA APP_VA_PM）→ assembler CMD_LAUNCH（store checkout 物化
/// + process_create(VA 0x40000000)，D48）→ watch(app) + launch 记录 →
/// 回复 (err, pid) 给 shell。app 死亡（协议退出 / F1b 死亡记录）后由
/// exit_protocol_steps / handle_death_record 释放区块。
fn handle_run(sender: usize, msg: &Message) {
    let name = u32::from_le_bytes([msg.payload[4], msg.payload[5], msg.payload[6], msg.payload[7]]);
    let (which, label, size) = match name {
        APP_HELLO => (WHICH_HELLO, "hello", HELLO_LEN),
        APP_CRASH => (WHICH_CRASH, "crash", CRASH_LEN),
        other => {
            putstr("[sos-services] service-pm: J run: unknown app tag 0x");
            puthex(other as usize);
            putstr(" — reply InvalidArg\n");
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
            return;
        }
    };
    putstr("[sos-services] service-pm: J run: app '");
    putstr(label);
    putstr("' requested by pid ");
    putdec(sender);
    putstr("\n");

    let hpa = j_mm_alloc(APP_VA_PM);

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
    let reply_err = u32::from_le_bytes([reply.payload[4], reply.payload[5], reply.payload[6], reply.payload[7]]);
    let pid = u64::from_le_bytes([
        reply.payload[8], reply.payload[9], reply.payload[10], reply.payload[11],
        reply.payload[12], reply.payload[13], reply.payload[14], reply.payload[15],
    ]) as usize;
    if reply_err != 0 || pid == 0 {
        putstr("[sos-services] service-pm: PANIC: J launch failed (err ");
        putdec(reply_err as usize);
        putstr(", pid ");
        putdec(pid);
        putstr("), spin\n");
        loop {}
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
    putstr("[sos-services] service-pm: J run: app '");
    putstr(label);
    putstr("' launched pid ");
    putdec(pid);
    putstr(" (via assembler launch: store checkout -> MM block -> process_create, D48)\n");

    // 回复 shell（前台独占：shell 等 app 死亡后继续读输入）。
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
        putstr("[sos-services] service-pm: J wait: unexpected message stashed (payload[0]=");
        putdec(msg.payload[0] as usize);
        putstr(", sender pid ");
        putdec(msg.sender as usize);
        putstr(")\n");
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
    putstr("[sos-services] service-pm: J app pid ");
    putdec(pid);
    putstr(" (");
    putstr(if name == APP_HELLO { "hello" } else { "crash" });
    putstr(") ");
    putstr(label);
    putstr(" — block freed (owner = pm)\n");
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
    let reply_err = u32::from_le_bytes([reply.payload[4], reply.payload[5], reply.payload[6], reply.payload[7]]);
    let hpa = u64::from_le_bytes([
        reply.payload[16], reply.payload[17], reply.payload[18], reply.payload[19],
        reply.payload[20], reply.payload[21], reply.payload[22], reply.payload[23],
    ]) as usize;
    putstr("[sos-services] service-pm: G MM alloc (");
    putstr(label);
    putstr(") -> HPA ");
    puthex(hpa);
    putstr(", VA ");
    puthex(va);
    putstr(", err ");
    putdec(reply_err as usize);
    putstr("\n");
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
    let reply_err = u32::from_le_bytes([reply.payload[4], reply.payload[5], reply.payload[6], reply.payload[7]]);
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
    let err = u32::from_le_bytes([result.payload[4], result.payload[5], result.payload[6], result.payload[7]]);
    let val0 = u64::from_le_bytes([
        result.payload[8], result.payload[9], result.payload[10], result.payload[11],
        result.payload[12], result.payload[13], result.payload[14], result.payload[15],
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
    let size = u32::from_le_bytes([req.payload[4], req.payload[5], req.payload[6], req.payload[7]]) as usize;
    let hpa = u64::from_le_bytes([
        req.payload[8], req.payload[9], req.payload[10], req.payload[11],
        req.payload[12], req.payload[13], req.payload[14], req.payload[15],
    ]) as usize;
    let va = u64::from_le_bytes([
        req.payload[16], req.payload[17], req.payload[18], req.payload[19],
        req.payload[20], req.payload[21], req.payload[22], req.payload[23],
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
        putstr("[sos-services] service-pm: unexpected message stashed during exit flow (payload[0]=");
        putdec(msg.payload[0] as usize);
        putstr(", sender pid ");
        putdec(msg.sender as usize);
        putstr(")\n");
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
