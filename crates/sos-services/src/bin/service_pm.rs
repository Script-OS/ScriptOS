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
use sos_services::cap_protocol::{
    CAP_IPC_USE, CAP_STORE_READ, CAP_TARGET_USER, CMD_CAP_GRANT, CMD_CAP_QUERY, CMD_CAP_REVOKE,
    CMD_SYSTEM_REQUEST, DIE_MAGIC, G_MAGIC, GO_MAGIC, RESULT_MAGIC, USER_ID,
};
use sos_services::console::{putdec, puthex, puthex_bytes, putstr};
use sos_services::mm_protocol::{CMD_ALLOC, CMD_FREE, CMD_RECLAIM};
use sos_services::pm_protocol::{IP_PID, MAGIC_WITHDRAW, MAGIC_WITHDRAW_ACK, PM_PID};
use sos_services::protocol::{CMD_CREATE, CMD_DONE, CMD_EXIT_REQUEST};
use sos_services::reg_protocol::{CMD_DEREG_PROC, CMD_LOOKUP, CMD_REGISTER};
use sos_services::store_protocol::{
    ASM_HPA, ASM_PID, CLIENT_HPA, CS_PID, ERR_CAP_DENIED, ERR_CAP_EXPIRED, ERR_SUCCESS,
    CMD_COMMIT, IMAGE_VA, MEGAPAGE, STORE_HPA, ST_PID,
};
use sos_services::syscall;

/// MM 的 well-known pid（回收区块请求的目标）。
const MM_PID: usize = 2;
/// pending 暂存上限（并发 exit_request 交错防护；场景峰值 ~3，8 为裕量）。
const PENDING_MAX: usize = 8;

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
/// 进程快照表容量 = 内核进程表（MAX_PROCS 12；pid 即下标）。
const SNAP_CAP: usize = 12;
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
    let f1b_done = unsafe { *F1B_DONE.0.get() };
    if sender == ST_PID && !f1b_done {
        unsafe { *F1B_DONE.0.get() = true };
        f1b_scenario();
    }

    // Task G（D45）：G 场景接 F1b 后（同一触发点、F1b 之后顺序执行）——
    // 彼时 store 处于批准等待并继续服务 checkout/commit（D43「teardown
    // 期间依赖可读」），cap interception 的逐轮验证以真实 IPC 完成；
    // 场景结束后继续 pid 6 的退出协议（dereg/withdraw/reclaim/批准）。
    let g_done = unsafe { *G_DONE.0.get() };
    if sender == ST_PID && !g_done {
        unsafe { *G_DONE.0.get() = true };
        g_scenario();
    }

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

    if sender == IP_PID {
        putstr("[sos-services] service-pm: all services exited via pm protocol — final self-exit (D43)\n");
        syscall::process_exit();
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
    // 分配 3 块后池满——G 之后无新分配，退出级联的 reclaim 计数不回归）。
    let code_x = g_mm_alloc(G_CODE_X_VA, "bot X code");
    let code_y = g_mm_alloc(G_CODE_Y_VA, "bot Y code");
    let data = g_mm_alloc(G_DATA_VA, "checkout data");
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
            if !stash(&m) {
                putstr("[sos-services] service-pm: PANIC: pending overflow (G wait), spin\n");
                loop {}
            }
            continue;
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
