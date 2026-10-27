//! `sos-services` —— 系统服务栈支持库（Task D1，D33）。
//!
//! 本 crate 的 bin（service-pm / client-test）是 **VU 用户态进程**：每进程
//! 独立 Sv39 根（E5）、统一链接 VA 0x40000000、镜像由 QEMU loader 装配期
//! 装入（D29 同机制）。所有能力经 `shared/` 契约（D31）的 VU ecall 进入
//! sos-kernel，本 crate **不含任何内核实现**（调度、页表、队列都在内核）。
//!
//! 模块：
//! - [`syscall`]：VU ecall 封装（print/yield/ipc_send/ipc_recv/process_create/
//!   map_block/unmap_block/process_exit/watch/time，编号见 shared/）。
//!   （仅 riscv64 目标编译——含 ecall 内联汇编；host 测试构建见 wasm 模块）
//! - [`console`]：经 print syscall 的输出（putstr/putdec/puthex）。
//!   （仅 riscv64 目标编译，理由同 syscall）
//! - [`protocol`]：service-pm 请求/回复 Message.payload 布局（P1 汇编客户端
//!   按同布局硬编码，见 sos-kernel/src/p1.S 注释互指）。
//! - [`cap_protocol`]：service-pm cap 命令组（Task G，D45——query /
//!   grant-timeboxed / revoke / system_request，权限位与用户标签）。
//! - [`exec_protocol`]：service-exec 双轨执行器常量（Task I，D46）。
//! - [`wasm`]：wasm MVP 解释器子集（Task I，D46——service-exec 的执行核心；
//!   纯逻辑无内联汇编，host 上可 `cargo test --lib` 验证解析/执行语义）。

#![no_std]

// ---------------------------------------------------------------------------
// Task N1（2026-08-16）：服务级 NORMAL 静默 gate（quiet()）。
// 三模式 debug 分级（2026-08-17）：追加 clean() gate（纯净 NORMAL）。
//
// 启动模式字节 = shared-cache.bin offset 0x20（'V'/'D'/'N'，run.sh 生成
// 写入），VA 0x89000020（共享包 cache 区经内核共享中间表 U=1 R 映射进全部
// VU 根，服务可直读；与内核 mmu.rs / p1.S / p2.S 同源读点）。三元化：
// - 'V' = VERIFY（quiet() 与 clean() 均恒 false——全部日志逐字打印）；
// - 'D' = 应用级 debug（quiet() 为 true——协议步骤日志静默；clean() 为
//   false——命令执行证据行照常打印，承载 interactive-debug 全判定集）；
// - 'N' = 纯净 NORMAL（quiet() 与 clean() 均 true——仅用户可见输出）。
// 任何其它值一律按 VERIFY（防御性默认）。
//
// **实现形态（与规格「首次调用缓存到 static」的偏差，coder 实测修正）**：
// 本函数**每次调用直读模式字节，不落任何可变 static**。原因：cache 区
// 装载的服务（shell/blk/net/exec——映像 R|X、无 W）有「零可变 static，
// .bss/.data 为空」硬纪律（shell_entry.S/blk_entry.S/net_entry.S 头注释）——
// 缓存 static 会使 .bss 非空，其首次写入（缓存赋值）在 R|X 映像区触发
// store page fault 死亡（VERIFY 实测 fatal scause=15 stval 落在 .bss）。
// 逐次读语义与缓存等价：模式字节 boot 后不回写（常数），「值非 'N' 恒
// false」不变；代价 = 每次 gate 判定一次 volatile 读（协议步骤频率，非
// 热路径）。
//
// 用法：协议步骤日志（exit_request 发送/批准、registry dereg/register
// ack、MM alloc/map/reclaim 成功行、cap grant/revoke 常规行、GO/boot/
// ready 行、launch 协议行、blk/net 协议步骤行）包 `if !quiet() { ... }`
// gate。**不得 gate**：err != Success 路径打印、PANIC/fatal/死亡记录、
// CAP 拒绝诊断、shell 用户可见输出（提示符/回显/应用输出/命令结果）。
// 例外（run.sh NORMAL 判定的证据行；历史 N1 实现事实见 crates/README.md）：pm 的
// shell/vfs exit granted 行、FS vfs 创建/授权行、vfs boot/registered 行、
// vfs tmpfs per-command 结果行、store branch create/switch 行——这些
// 证据行在 'D' 下保持打印（interactive-debug 判定锚点）、在 'N' 下由
// **clean()** gate 静默（纯净面）。shell 委托行（cd -> ok 等）同纪律。
// ---------------------------------------------------------------------------

/// NORMAL 面静默？（读模式字节；值非 'V' 恒 true——'D'/'N' 均静默协议
/// 步骤日志，与内核 mmu.rs mode_normal() 同纪律；'V' 恒 false 逐字打印）。
/// 无缓存 static（R|X 映像零 .bss 纪律，见模块头注释）。
#[cfg(target_arch = "riscv64")]
pub fn quiet() -> bool {
    // SAFETY：VA 0x89000020 在 cache 区 U=1 R 共享映射内（全部 VU 根）。
    unsafe { core::ptr::read_volatile(0x8900_0020usize as *const u8) != b'V' }
}

/// 纯净 NORMAL？（读模式字节；值 == 'N' 才 true——'D' 与 'V' 均 false）。
/// 证据行 gate：N1 例外清单（exit granted pid 10/13、FS vfs created、
/// cap grant 行、vfs boot/registered、tmpfs per-command 行、store branch
/// create/switch 行）、pm exec 证据行、shell 委托行——'N' 下静默、
/// 'D'（interactive-debug 判定锚点）与 'V' 保持打印。无缓存 static
/// （理由同 quiet()）。
#[cfg(target_arch = "riscv64")]
pub fn clean() -> bool {
    // SAFETY：VA 0x89000020 在 cache 区 U=1 R 共享映射内（全部 VU 根）。
    unsafe { core::ptr::read_volatile(0x8900_0020usize as *const u8) == b'N' }
}

/// host 构建（`cargo test --lib` 的 wasm 模块验证）：无模式字节——
/// 恒 false（VERIFY 语义，防御性默认）。
#[cfg(not(target_arch = "riscv64"))]
pub fn quiet() -> bool {
    false
}

/// host 构建：恒 false（VERIFY 语义，防御性默认）。
#[cfg(not(target_arch = "riscv64"))]
pub fn clean() -> bool {
    false
}

pub mod wasm;

/// service-pm 请求/回复协议（Task D1 约定；P1 汇编客户端互指）。
///
/// Message.payload 为 [u8; 32]，sender/recver 由内核填写（D31）。
/// - 请求：payload[0] = 命令；参数字段按 4 字节对齐的小端整数。
/// - 回复：payload[0] = 命令回显；payload[4..8] = `Error`（u32 LE）；
///   payload[8..16] = 新 pid（u64 LE，仅 Error::Success 时有效）。
pub mod protocol {
    /// 命令 1：创建进程。参数：payload[4..8]=镜像大小 u32 LE、
    /// payload[8..16]=镜像 HPA u64 LE、payload[16..24]=目标 VA u64 LE。
    pub const CMD_CREATE: u8 = 1;
    /// 命令 2：客户端校验完成（service-pm 打印 D1 OK；F1 起 pm 常驻——
    /// 打印后预创建 store/client/assembler 并继续服务，不再退出，D43）。
    pub const CMD_DONE: u8 = 2;
    /// 命令 3：退出请求（F1，D43）。服务请求退出 → pm 执行退出流程
    /// （通知 IPC-REG 注销条目 → 通知依赖者撤出并等 ack → 通知 MM 回收
    /// 区块 → 回复批准）。请求方收到批准（payload[0]=3、[4..8]=Success）
    /// 后自行调内核 process_exit = pm 流程末步（syscall 契约无「代退」
    /// 语义，见 shared/ SYSCALL_PROCESS_EXIT）。
    pub const CMD_EXIT_REQUEST: u8 = 3;
}

/// service-pm 退出协议辅助常量（F1，D43；与 protocol 模块互指）。
///
/// 退出流程（pm 侧顺序，日志序列 = 注销→依赖撤出→区块回收→exit）：
/// 1. 向 IPC-REG 发 CMD_DEREG_PROC(pid)，拿回该 pid 条目的依赖者表；
/// 2. 逐依赖者发 withdraw 通知（MAGIC_WITHDRAW + 提供者 pid）并**阻塞等
///    ack**（MAGIC_WITHDRAW_ACK）——D40① 依赖者先撤、提供者后回收；
/// 3. 向 MM 发 CMD_RECLAIM(pid) 回收其全部区块（MM 已退出时 InvalidPid
///    → 记日志跳过）；
/// 4. 回复批准（命令回显 + Success），请求方内核 exit 为末步。
pub mod pm_protocol {
    /// pm → 依赖者的撤出通知魔数（payload[0..4]；[4..8]=提供者 pid u32 LE）。
    pub const MAGIC_WITHDRAW: u32 = 0xF143_0001;
    /// 依赖者 → pm 的撤出完成 ack（payload[0..4]；[4..8]=提供者 pid）。
    pub const MAGIC_WITHDRAW_ACK: u32 = 0xF143_0002;
    /// pm / IPC-REG 的 well-known pid（D33/D34）。
    pub const PM_PID: usize = 1;
    pub const IP_PID: usize = 3;
}

/// service-pm cap 命令组协议（Task G，D45：CAP 能力并入 PM；只追加新命令
/// 编号 4-7，命令 1-3 语义不变）。
///
/// CAP = (权限位集, UserID, 时限)——单用户标签（D41），CAP 集 boot 时静态
/// 定义（PM 内常量，见 service_pm.rs）；进程启动快照 = 创建时从当前用户
/// CAP 集拷贝子集存入 PM 进程记录（拷贝语义：后续用户 CAP 变化不影响已建
/// 进程，D10）；临时授权 = (目标 pid, cap 位, rdtime deadline)，逐次检查
/// 真实过期。
///
/// - cap_query：请求 payload[0]=4、[4..12]=目标 pid u64 LE、[12..16]=cap
///   u32 LE（cap 位，可为位组合）。回复 [4..8]=`shared::Error`
///   （Success = 快照含权或授权有效；CapExpired = 授权过期已被消费；
///   CapDenied = 无快照权且无有效授权）、[8..16]=判定授权的 deadline u64
///   LE（Success/CapExpired 时有效；快照命中 = 0）。**store 的 checkout
///   interception 检查点（D40③）经本命令向 PM 查询请求者权限**。
/// - cap_grant_timeboxed：请求 payload[0]=5、[4..12]=目标 pid u64 LE、
///   [12..16]=cap u32 LE、[16..24]=deadline u64 LE（rdtime ticks；调用方
///   经 SYSCALL_TIME 取当前值后加时限）。同 (目标, cap) 已有授权则覆盖。
///   回复 [4..8]=Error。
/// - cap_revoke：请求 payload[0]=6、[4..12]=目标 u64 LE（pid = 撤销该进程
///   临时授权；[`CAP_TARGET_USER`] = 撤销**用户级** CAP 集位——影响此后
///   创建的进程快照，不影响已建进程快照，D10）、[12..16]=cap u32 LE。
///   回复 [4..8]=Error。
/// - system_request：请求 payload[0]=7（运行期 SYSTEM 权限请求）。回复
///   [4..8]=`shared::Error::CapDenied`——**恒拒**：SYSTEM 仅开机/单用户
///   模式入口（D12），运行期无任何进入路径（B2 类型级不可构造保持，本
///   命令 = 服务层拒绝诊断面）。
pub mod cap_protocol {
    pub const CMD_CAP_QUERY: u8 = 4;
    pub const CMD_CAP_GRANT: u8 = 5;
    pub const CMD_CAP_REVOKE: u8 = 6;
    pub const CMD_SYSTEM_REQUEST: u8 = 7;
    /// 权限位（cap 位集 u32；只追加新位）。
    /// 存储资源读权限（store checkout 的 interception 检查对象，D40③）。
    pub const CAP_STORE_READ: u32 = 1 << 0;
    /// IPC 使用权限（用户默认持有；POC 场景的第二个位）。
    pub const CAP_IPC_USE: u32 = 1 << 1;
    /// **Task FS-1（D51/D52，只追加新位）**：文件系统读权限（vfs 的
    /// LS/STAT/READ interception 检查对象——D40③ 同款访问点拦截）。
    /// 注：任务规格草案写「FS_READ=2/FS_WRITE=4」，但值 2 已被 CAP_IPC_USE
    /// 占用（G 语义不回归约束），故取下一组空闲位 1<<2 / 1<<3——位值
    /// 偏差已在 Coder Result 披露待架构师追认。
    pub const CAP_FS_READ: u32 = 1 << 2;
    /// 文件系统写权限（vfs 的 WRITE/MKDIR/RM/SNAPSHOT/ROLLBACK 拦截对象）。
    pub const CAP_FS_WRITE: u32 = 1 << 3;
    /// 单用户标签（D41：同一 workspace 属多用户时权限不区分；CAP 集的
    /// UserID 成分 = 本常量）。
    pub const USER_ID: u32 = 0x7573_6572; // "user"
    /// cap_revoke 的用户级目标哨兵（撤销用户 CAP 集位——此后创建的进程
    /// 快照不再含该位；已建进程快照不受影响，D10 拷贝语义）。
    pub const CAP_TARGET_USER: u32 = 0xFFFF_FFFF;
    /// G 场景编排：PM → checkout bot 的 go 魔数（payload[0..4]）。
    pub const GO_MAGIC: u32 = 0x6000_0001;
    /// G 场景编排：bot → PM 的轮次结果魔数（payload[0..4]；[4..8]=store
    /// 回复 err u32 LE、[8..16]=store 回复 val0 u64 LE）。
    pub const RESULT_MAGIC: u32 = 0x6000_0002;
    /// G 场景编排：PM → bot 的退出魔数（payload[0..4]；bot 收到后
    /// process_exit——释放 IPC 池槽，bot Y 创建需要：池 72 已满）。
    pub const DIE_MAGIC: u32 = 0x6000_0003;
    /// G 场景 commit 的内容对象魔数（checkout 成功后的字节级物化证据）。
    pub const G_MAGIC: u32 = 0x6000_A001;
}

/// service-mm 协议（Task D2，D34；P1 汇编客户端互指）。
///
/// - alloc：请求 payload[0]=1、**payload[8..16]=目标 VA u64 LE（0/非法值 =
///   默认 BLOCK_VA；E2b 追加——store 的 3 块映射不同 VA）**。回复 payload[0]=1、
///   [4..8]=Error、[8..16]=块 VA u64 LE、[16..24]=块 HPA u64 LE（Success 时有效）。
///   P1 汇编遗留请求该字段为 D1 残留（0x86E00000 等），MM 按 2MiB 对齐 +
///   用户区校验后回落默认 VA（回落记日志、不静默）——0/残留均走默认路径，
///   D2 行为不变（p1.S 实测互指）。
/// - free：请求 payload[0]=2、[4..12]=块 HPA u64 LE。回复 [4..8]=Error。
/// - ping：请求 payload[0]=3（E6 排空填充：只记日志不回复）。
/// - map（E2b）：请求 payload[0]=4、[4..12]=HPA u64 LE、[12..20]=VA u64 LE、
///   [20..28]=perm u64 LE（bit0=R、bit1=W，与内核 map_block 同义）。把指定
///   HPA（须在区块池内）映射到**请求方进程自身**的指定 VA——共享读数据面：
///   service-store 把客户端的区块映射进自己的根（信任模型：client 把 HPA 交给
///   store——checkout 的 CAP 权限管控已由 Task G 落地（D40③ 检查点，见
///   service_store.rs）；commit 仍属 POC 内部信任，单用户场景）。回复 [4..8]=Error。
/// - reclaim（F1，D43）：请求 payload[0]=5、[4..12]=pid u64 LE。回收该 pid
///   名下全部区块（unmap + 置空闲，owner 追踪见 service_mm）。回复 [4..8]=Error、
///   [8..16]=回收块数 u64 LE。pm 退出流程的区块回收步。
/// - shutdown（F1 终局）：请求 payload[0]=6。MM 回 ack 后走 pm 退出协议
///   （exit_request → 批准 → 内核 exit）。
pub mod mm_protocol {
    pub const CMD_ALLOC: u8 = 1;
    pub const CMD_FREE: u8 = 2;
    /// E6 场景填充命令（服务只记日志不回复，避免回复淹没客户端队列）。
    pub const CMD_PING: u8 = 3;
    /// E2b 共享映射命令（HPA → 请求方进程自身 VA）。
    pub const CMD_MAP: u8 = 4;
    /// F1 退出流程区块回收命令（pm → MM；回收 pid 名下全部区块）。
    pub const CMD_RECLAIM: u8 = 5;
    /// F1 终局 shutdown（ack 后走 pm 退出协议）。
    pub const CMD_SHUTDOWN: u8 = 6;
    /// 区块映射到请求方进程的目标 VA（D34 场景固定）。
    pub const BLOCK_VA: usize = 0x5000_0000;
    /// perm R|W（bit0=R、bit1=W；无 X——数据区块）。
    pub const PERM_RW: usize = 0x3;
    /// perm R（E2b 共享读：store 只读客户端区块）。
    pub const PERM_R: usize = 0x1;
    /// 区块池容量（D34 6 块；F1 D44 + 裁决 2026-08-14：6→8——新增 2 块为
    /// 「死亡镜像复用」：client-store 镜像块 0x86400000（E2b 末死亡）与
    /// P3 镜像块 0x86E00000（D2 前死亡）。分配顺序纪律见 service_mm
    /// BLOCK_POOL 注释）。
    pub const POOL_SIZE: usize = 8;
}

/// service-ipc-reg 协议（Task D2，D34；P1 汇编客户端互指）。
///
/// - register：请求 payload[0]=1、[4..8]=名字 u32 LE（4 字节标签）、
///   [8..12]=pid u32 LE。回复 [4..8]=Error。D42 语义：**进程 provider**
///   （kind=KIND_PROC、owner=该 pid），进程经 pm 退出协议死亡时条目自动
///   注销（CMD_DEREG_PROC）。
/// - lookup：请求 payload[0]=2、[4..8]=名字 u32 LE。
///   回复 [4..8]=Error（未注册 = NotFound）、[8..16]=pid u64 LE（命中时）、
///   [16..20]=kind u32 LE（F1 追加：KIND_PROC / KIND_ASM_ENTRY）。
/// - done：请求 payload[0]=3（客户端 D2 校验完成：服务打印 D2 OK 后
///   进入 E2b 编排；F1 起不再自行退出——D43 走 pm 退出协议）。
/// - register-asm（F1，D42）：请求 payload[0]=4、[4..8]=名字 u32 LE。
///   **装配器条目 provider**（kind=KIND_ASM_ENTRY、owner=发送方=装配器），
///   库绑定随装配图条目存活（装配器经 CMD_DEREG_ASM 显式注销；装配器进程
///   死亡时随 owner 自动注销）。回复 [4..8]=Error。
/// - dereg-asm（F1）：请求 payload[0]=5、[4..8]=名字 u32 LE。装配器撤包/
///   L-Raise 回滚用。回复 [4..8]=Error。
/// - dereg-proc（F1，D43）：请求 payload[0]=6、[4..12]=pid u64 LE。注销该
///   pid 名下全部条目（两种 kind），并从其余条目的依赖表中剔除该 pid。
///   回复 [4..8]=Error、[8..12]=注销条目数 u32 LE、[12..16]=依赖者数
///   u32 LE、[16..32]=依赖者 pid 表（u32 LE × 4，上限见 DEP_MAX）。
/// - bind-dep（F1，E12）：请求 payload[0]=7、[4..8]=名字 u32 LE、
///   [8..12]=依赖者 pid u32 LE。装配器把「d 键 → 系统进程 provider」的
///   解析记成运行时依赖边（committed view），provider 死亡时依赖者获
///   withdraw 通知（D40①）。回复 [4..8]=Error。
pub mod reg_protocol {
    pub const CMD_REGISTER: u8 = 1;
    pub const CMD_LOOKUP: u8 = 2;
    pub const CMD_DONE: u8 = 3;
    /// F1 装配器条目 provider 注册（owner=发送方）。
    pub const CMD_REGISTER_ASM: u8 = 4;
    /// F1 装配器条目显式注销（撤包 / L-Raise 回滚）。
    pub const CMD_DEREG_ASM: u8 = 5;
    /// F1 注销某 pid 全部条目（pm 退出流程步 1）。
    pub const CMD_DEREG_PROC: u8 = 6;
    /// F1 运行时依赖边登记（E12 系统级命中）。
    pub const CMD_BIND_DEP: u8 = 7;
    /// 条目类型：进程 provider（与服务进程存活绑定，D42/D43）。
    pub const KIND_PROC: u32 = 0;
    /// 条目类型：装配器条目 provider（库绑定，随装配图条目存活，D42）。
    pub const KIND_ASM_ENTRY: u32 = 1;
    /// D2 场景注册的名字标签（"PM  " 的 u32 LE）。
    pub const NAME_PM: u32 = 0x2020_4D50;
    /// 每条目依赖者表上限（POC 规模；dereg-proc 回复载荷可装 4 个 u32）。
    pub const DEP_MAX: usize = 4;
    /// J4（D50，池 88 适配）：IPC-REG → client-test（P3）的 D2 done 退出
    /// 信号（payload[0..4]）。P3 的 bye 先行（P1 的 D2 步骤 0 依赖），
    /// **内核 exit 延后到本信号之后**——P3 在 D2 E6 洪水期间保持存活
    /// （其 4 个 IPC 池槽被占用），使池 88 下洪水动力学与 84 池世界逐字
    /// 一致（见 proc.rs IPC_POOL_TOTAL 注释）。D2 OK 后 IPC-REG 发送，
    /// P3 收到即 process_exit（pm 批准已先行、watch 已清 → 无死亡记录）。
    pub const MAGIC_P3_EXIT_GO: u32 = 0xD2D0_0001;
}

/// service-store 协议（Task E2b；client-store 与 P1 汇编客户端互指）。
///
/// 数据面约束（D36）：`Message.payload` 仅 32 字节，装不下
/// 「命令 + 错误 + 32 字节 revision 地址」——内容与地址一律经 **MM 共享区块**
/// 传递：客户端经 MM alloc 一块 2MiB 区块（映射进客户端根，VA 0x50000000），
/// 写内容（或 32 字节 revision / 历史条目）到区块 offset 0，请求载荷只带
/// 该区块 HPA（8 字节）；service-store 把同一 HPA 映射进**自己的根**
/// （VA 0x50000000，D36）后读写同一物理区块。双向数据面，逐字节语义真实。
///
/// 命令（请求 payload[0]）：
/// - go（=1）：P1 汇编客户端的 E2b 启动信号（仅 P1→client-store；
///   payload[4..8] = MAGIC_GO u32，唤醒等待中的客户端，D36 编排）。
/// - commit（=2）：请求 [4..12]=区块 HPA u64 LE、[12..16]=内容长度 u32 LE；
///   内容在区块 offset 0。服务端经 MM map 把该 HPA **只读**映射进自身根的
///   瞬时 VA（[`store_protocol::SCRATCH_VA`]，与 3 块存储区块 VA 不重叠）后
///   直接借用切片切块/去重/推进分支指针（E2a `Repo` 零拷贝），随后以 R|W 重映射
///   同一 VA 把 32 字节 revision 写回区块 offset 0。
/// - checkout（=3）：请求 [4..12]=区块 HPA u64 LE；revision（32B）在区块
///   offset 0。服务端读回对象并逐层哈希校验，物化内容写入区块 offset 0。
/// - branch（=4）：请求 [4..8]=动作 u32 LE（1=create、2=switch）、
///   [8..12]=分支名 u32 LE（4 字节标签，如 "main"/"dev "；服务端去尾随空格）。
/// - history（=5）：请求 [4..12]=区块 HPA u64 LE、[12..16]=分支名 u32 LE。
///   服务端把链上条目写入区块 offset 0：`[u32 count][(u64 seq)(32B revision)
///   × count]`（最新在前）。
/// - done（=6）：客户端 E2b 校验完成：服务端回 ack 后打印 final stats 与
///   E2b terminal 行，再向 IPC-REG 发 bye。**F1 起不再释放区块/退出**——
///   3 块 RAM 后端保留继续服务装配器（F1 的图/包 commit 与 checkout），
///   区块回收与退出改由 F1 末的 pm 退出协议执行（D43）。
/// - shutdown（=7，F1 终局）：装配器发起——本进程走 pm 退出协议
///   （exit_request → pm 流程：注销 stor 条目 → 依赖者撤出 → MM 回收
///   3 块 → 批准 → 内核 exit）。
/// - branch-tip（=8，J4/D50 追加——只追加新命令，1-7 语义不变）：请求
///   [4..8]=分支名 u32 LE。回复 [0]=8、[4..8]=err、[8..16]=tip seq u64
///   （最新在前链首）、[16..24]=tip revision 前 8 字节 u64。shell 的
///   `snapshot <name>` 经本命令打印新分支 tip；完整 32B 地址由本服务日志
///   打印（puthex_bytes）。
///
/// 回复（全部命令，payload）：[0]=命令回显、[4..8]=错误码 u32 LE、
/// [8..16]=值 0 u64 LE、[16..24]=值 1 u64 LE（commit：块数/去重块数；
/// checkout：内容长度；history：条目数；branch-tip：seq/地址前 8 字节；
/// branch/done/shutdown：0）。
///
/// 错误码（payload[4..8]，服务级命名空间；与 shared::Error 的 syscall 层
/// 错误码独立）：0=Success、1=RevisionNotFound、2=BranchNotFound、
/// 3=BranchExists、4=BranchTipEmpty、5=ObjectNotFound、6=HashMismatch、
/// 7=MalformedObject、8=Backend、9=InvalidArg（参数非法/区块不可映射/
/// 内容超区块上限）。**Task G 追加（D45，只追加）**：10=CapDenied、
/// 11=CapExpired（checkout interception 检查点的结构化拒绝——store 向
/// PM cap_query 请求者无权限/授权过期，D40③）。
pub mod store_protocol {
    pub const CMD_GO: u8 = 1;
    pub const CMD_COMMIT: u8 = 2;
    /// Checkout request [12..16] may bound materialized bytes before shared-block write;
    /// zero is the full legacy block limit. VFS supplies its smaller I/O window bound.
    pub const CMD_CHECKOUT: u8 = 3;
    pub const CMD_BRANCH: u8 = 4;
    pub const CMD_HISTORY: u8 = 5;
    pub const CMD_DONE: u8 = 6;
    /// F1 终局 shutdown（装配器 → store：走 pm 退出协议）。
    pub const CMD_SHUTDOWN: u8 = 7;
    /// J4（D50）分支 tip 查询（只追加新命令，1-7 语义不变；shell snapshot
    /// 打印新分支 tip——seq + revision 前 8 字节，完整地址见 store 日志）。
    pub const CMD_BRANCH_TIP: u8 = 8;
    /// Retained lorefs: publish a committed tree as this branch's exact FS root.
    /// Tree bytes are bounded by vfs_protocol::FS_CONTENT_MAX.
    pub const CMD_COMMIT_FS_ROOT: u8 = 9;
    /// Retained lorefs: request [4..12]=client HPA, [12..16]=branch tag;
    /// write exact 32-byte FS root at shared block offset 0, then reply with status.
    pub const CMD_FS_ROOT: u8 = 10;
    /// Retained lorefs: reply [8]=current branch name length, [9..]=UTF-8 bytes.
    /// Names exceeding the reply's 23-byte space are rejected by the store owner.
    pub const CMD_CURRENT_BRANCH: u8 = 11;
    /// 分支动作：1=create、2=switch。
    pub const BRANCH_CREATE: u32 = 1;
    pub const BRANCH_SWITCH: u32 = 2;
    /// P1 → client-store 的启动信号魔数（payload[0..4]）。
    pub const MAGIC_GO: u32 = 0xE2B0_0001;
    /// IPC-REG → service-assembler 的 F1 启动信号（payload[0..4]；E2b bye 后发送）。
    pub const MAGIC_GO_F1: u32 = 0xF1A0_0001;
    /// service-assembler → IPC-REG 的 F1 终局信号（payload[0..4]；装配器
    /// 收到 store 退出流程的 withdraw 通知并 ack 后发送——IPC-REG 据此
    /// shutdown MM 并走 pm 退出协议）。
    pub const MAGIC_F1_TERMINAL: u32 = 0xF1A0_0002;
    /// NORMAL boot：assembler j_prep + 数据块归还完成后发给 pm（payload[0..4]）。
    /// pm 收到后再跑 shell 相位——否则 shell 提前接输入 exec 与 j_prep 抢池
    /// （'D' 实测 echo/exec + j_prep = 9/8 → commit err 9）。
    pub const MAGIC_PREP_READY: u32 = 0xF1A0_0003;
    /// service-store 的 well-known 槽（slot 6 = pid 6；P2/P3 占 slot 4/5，
    /// 内核进程表 8 槽 0-7——E2b 规格的「pid 4/5」与槽位事实冲突，以本常量为准）。
    pub const ST_PID: usize = 6;
    /// client-store 的 well-known 槽（slot 7 = pid 7）。
    pub const CS_PID: usize = 7;
    /// service-assembler 的 well-known 槽（slot 8 = pid 8，D36/D44）。
    pub const ASM_PID: usize = 8;
    /// service-store 镜像 HPA（QEMU loader 装入；IPC-REG 经 process_create 创建）。
    pub const STORE_HPA: usize = 0x8620_0000;
    /// client-store 镜像 HPA。
    pub const CLIENT_HPA: usize = 0x8640_0000;
    /// service-assembler 镜像 HPA（F1：QEMU loader 装入；service-pm 在
    /// D1 done 预创建——彼时 slot 0–7 全占用，确定性落入 slot 8）。
    pub const ASM_HPA: usize = 0x8660_0000;
    /// service-store 自注册的进程 provider 名（"stor" 的 u32 LE；E12
    /// 系统级优先的命中目标——d 键解析先查注册表，命中进程 provider
    /// 即系统级绑定）。
    pub const NAME_STOR: u32 = 0x726F_7473;
    /// 服务进程镜像大小（2MiB 区块粒度）与统一链接 VA。
    pub const MEGAPAGE: usize = 0x20_0000;
    pub const IMAGE_VA: usize = 0x4000_0000;
    /// service-store 的 3 块存储区块映射 VA（2MiB 对齐、彼此 2MiB 间距）。
    pub const STORE_BLOCK_VAS: [usize; 3] = [0x5000_0000, 0x5020_0000, 0x5040_0000];
    /// 客户端区块在 store 侧的瞬时映射 VA（2MiB 对齐；与存储区块 VA 不重叠，
    /// 数据面映射与存储区块同存——无需「拷入堆再重映射」）。
    pub const SCRATCH_VA: usize = 0x5060_0000;
    /// store → IPC-REG 的 E2b 完成信号（store 释放区块、打印 final stats 后发送；
    /// IPC-REG 收到后 process_exit，触发内核终局 SRST shutdown）。
    pub const MAGIC_BYE_E2B: u32 = 0xE2B0_B7E5;
    /// store → IPC-REG 的就绪信号（store 完成 3 块 boot alloc 后发送；IPC-REG
    /// 收到后才向 client-store 发 go——防 client 的 commit 与 store 的 boot
    /// alloc 在 store 收件箱中竞态，D36 实测修正）。
    pub const MAGIC_STORE_READY: u32 = 0xE2B0_0002;
    /// 服务错误码（0=Success 起，见模块头文档）。
    pub const ERR_SUCCESS: u32 = 0;
    pub const ERR_REVISION_NOT_FOUND: u32 = 1;
    pub const ERR_BRANCH_NOT_FOUND: u32 = 2;
    pub const ERR_BRANCH_EXISTS: u32 = 3;
    pub const ERR_BRANCH_TIP_EMPTY: u32 = 4;
    pub const ERR_OBJECT_NOT_FOUND: u32 = 5;
    pub const ERR_HASH_MISMATCH: u32 = 6;
    pub const ERR_MALFORMED_OBJECT: u32 = 7;
    pub const ERR_BACKEND: u32 = 8;
    pub const ERR_INVALID_ARG: u32 = 9;
    /// Task G（D45，D40③）：checkout 请求者无 CAP_STORE_READ（pm cap_query
    /// → CapDenied）——interception 检查点结构化拒绝。
    pub const ERR_CAP_DENIED: u32 = 10;
    /// Task G（D45）：checkout 请求者临时授权已过期（pm cap_query →
    /// CapExpired；授权被消费）。与 CapDenied 结构化区分。
    pub const ERR_CAP_EXPIRED: u32 = 11;
}

/// service-assembler 协议与包/装配图格式（Task F1，D39/D38/D42）。
///
/// 包格式（D39：peer-dependency 语义——依赖由环境供给而非打包自带）：
///   包描述符 = （d 依赖键表、p 提供键表、内容 revision 指向 service-store
///   对象），描述符本身经 store commit 成为内容寻址对象（包 revision）。
///   内容 revision = 包代码/载荷的 store 对象（POC 为标记 blob，装配时
///   检出校验存在性即内容可达证据）。
/// 装配图（D39）：实例化决策（装哪些包/版本/隔离域）——条目树 =
///   （条目名 4B 标签、包 revision 32B、realm u32）；图本身为 store 对象
///   （图 revision = commit）。版本键 = workspace 级 realm（D38：F1 单
///   realm，键模型预留 realm 参数常量 REALM_DEFAULT）。
///
/// 布局（写进装配器内容区块，逐字节小端；offset 常量与场景代码互指）：
/// - 包描述符：|magic u32|d_count u32|d keys u32×4|p_count u32|p keys
///   u32×4|code_len u32|code_rev 32B|（PKG_TOTAL = 80B）。
/// - 装配图：|magic u32|entry_count u32|entries（name u32 + pkg_rev 32B
///   + realm u32）×4|（GRAPH_TOTAL = 8 + 40×4 = 168B）。
pub mod asm_protocol {
    /// 包描述符魔数。
    pub const PKG_MAGIC: u32 = 0xF1A0_5001;
    /// 代码内容对象魔数（内容 revision 指向的 store 对象首 4 字节）。
    pub const CODE_MAGIC: u32 = 0xC0DE_F001;
    /// 装配图魔数。
    pub const GRAPH_MAGIC: u32 = 0xF1A0_6001;
    /// workspace 级 realm（D38：F1 单 realm；键模型预留 realm 参数常量）。
    pub const REALM_DEFAULT: u32 = 1;
    /// 条目/键上限（F1 场景规模：4 条目、每包 ≤4 d/p 键）。
    pub const MAX_ENTRIES: usize = 4;
    pub const MAX_KEYS: usize = 4;
    /// 包描述符布局 offset。
    pub const PKG_OFF_MAGIC: usize = 0;
    pub const PKG_OFF_D_COUNT: usize = 4;
    pub const PKG_OFF_D_KEYS: usize = 8;
    pub const PKG_OFF_P_COUNT: usize = 24;
    pub const PKG_OFF_P_KEYS: usize = 28;
    pub const PKG_OFF_CODE_LEN: usize = 44;
    pub const PKG_OFF_CODE_REV: usize = 48;
    /// 包描述符总长（80B）。
    pub const PKG_TOTAL: usize = 80;
    /// 装配图布局 offset。
    pub const GRAPH_OFF_MAGIC: usize = 0;
    pub const GRAPH_OFF_COUNT: usize = 4;
    pub const GRAPH_OFF_ENTRIES: usize = 8;
    /// 单条目 = name u32 + pkg_rev 32B + realm u32。
    pub const GRAPH_ENTRY_SIZE: usize = 40;
    /// 装配图总长（8 + 40×4 = 168B）。
    pub const GRAPH_TOTAL: usize = 168;
    /// F1 场景键标签（u32 = 4 字节标签的 LE 字节序；如 KEY_LIB = "lib "）。
    pub const KEY_LIB: u32 = 0x2062_696C; // "lib "
    pub const KEY_APP: u32 = 0x2070_7061; // "app "
    pub const KEY_CLI: u32 = 0x2069_6C63; // "cli "
    pub const KEY_BADK: u32 = 0x7064_6162; // "badp"（L-Raise 失败包条目）
    pub const KEY_MISS: u32 = 0x7373_696D; // "miss"
}

/// service-exec 双轨执行器常量（Task I，D46；service_exec.rs / run.sh /
/// 内核 proc.rs 日志互指）。
///
/// 运行期装载形态（D46）：
/// - 执行器映像（flat bin）由 QEMU loader 装入共享包 cache 区
///   +0x200000（HPA 0x89200000）；pm 在 I 场景经
///   process_create(源=cache 区 HPA, perm R|X) 运行期创建——「运行期从
///   存储装载程序」路径首次打通（内核证据行互指见 proc.rs create_process）。
/// - wasm 测试模块（131B 字节文件）由 run.sh 生成并装入 cache 区
///   +0x400000（HPA 0x89400000）；执行器经内核共享中间表的 U=1 R 只读
///   映射直读该 VA 装载模块（mmu.rs PTE_CACHE_LEAF）。
pub mod exec_protocol {
    /// service-exec well-known pid（D46；slot 9——I 场景以填充进程占位
    /// slot 2/5/6/7/8 后创建，确定性落入本槽，见 service_pm i_scenario 注释）。
    pub const EXEC_PID: usize = 9;
    /// 执行器映像 HPA（cache 区 0x89000000 + 0x200000；run.sh loader 装入）。
    pub const EXEC_CACHE_HPA: usize = 0x8920_0000;
    /// wasm 测试模块 VA（cache 区 0x89000000 + 0x400000；run.sh 装入）。
    pub const MODULE_CACHE_VA: usize = 0x8940_0000;
    /// 模块字节长度（与 run.sh printf 生成 + host 测试 fixture 互指）。
    pub const MODULE_LEN: usize = 131;
    /// 执行器可写状态块 VA（MM alloc 的 2MiB 区块，pm 经 map_block 映射进
    /// exec 根）：栈 0x40400000..0x40404000（16KiB，向下生长）、解释器
    /// 值栈 0x40404000..0x40404800（256×u64）、wasm 线性内存
    /// 0x40408000..0x40508000（64KiB = 1 页）。
    pub const EXEC_W_VA: usize = 0x4040_0000;
    /// 执行器栈顶（exec_entry.S 设置；栈向下生长 16KiB）。
    pub const EXEC_STACK_TOP: usize = EXEC_W_VA + 0x4000;
    /// 解释器值栈 VA。
    pub const EXEC_VALUE_STACK_VA: usize = EXEC_W_VA + 0x4000;
    /// wasm 线性内存 VA。
    pub const EXEC_LINEAR_MEM_VA: usize = EXEC_W_VA + 0x8000;
    /// pm 侧分配可写块的瞬时映射 VA（pm 根内空闲段；仅 pm 记账用）。
    pub const EXEC_W_VA_PM: usize = 0x5060_0000;
    /// pm → exec 的 go 魔数（payload[0..4]；创建 + 可写块映射后发送）。
    pub const GO_MAGIC: u32 = 0x4900_0001;
    /// exec → pm 的结果魔数（payload[0..4]；[4..8]=err u32（0=成功）、
    /// [8..16]=执行指令数 u64、[16..20]=import print 调用数 u32）。
    pub const RESULT_MAGIC: u32 = 0x4900_0002;
    /// 测试模块的精确执行指令数（解释器计数语义：每个分发的 opcode 计 1，
    /// 含 block/loop/end/br/br_if——74 = 4（const/set/block/loop）+
    /// 4×12（i=0..3 完整循环轮，各含 br 0）+ 4（i=4 末轮
    /// get/const/ge_u/br_if）+ 1（block end）+ 17（算术尾段 + 函数 end）。
    /// 与 wasm.rs host 测试断言同一常量。
    pub const EXPECTED_INSTRUCTIONS: u64 = 74;
    /// 期望的 import print 调用次数（"WASM" 4 字符 + "42" 2 数字）。
    pub const EXPECTED_PRINTS: u32 = 6;
}

/// Task J 交互闭环常量（D47/D48/D49；service-pm / service-assembler /
/// service-shell / service-hello / run.sh 互指）。
///
/// 相位（见 service_pm j_scenario 注释）：J 场景在 store 的 exit_request
/// 处理内（F1b/G 之后、store 退出协议之前）触发——彼时 store 处于批准
/// 等待并继续服务 checkout/commit、MM/assembler/IPC-REG 全部存活，
/// 且 G 的用户级 revoke 已生效（shell 快照无 STORE_READ → cat 的
/// D40③ interception 结构化 CapDenied，G 语义不绕过）。
pub mod shell_protocol {
    /// service-shell well-known pid（D49；slot 10——J 场景以填充进程占位
    /// slot 5/7/9 后创建，确定性落入本槽，见 service_pm j_scenario）。
    pub const SHELL_PID: usize = 10;
    /// shell 映像 HPA（共享包 cache 区 0x89000000 + 0x600000；run.sh
    /// loader 装配期装入；pm 经 process_create(源=cache 区 HPA, R|X)
    /// 运行期创建——与 service-exec 同模式，D46/D49）。
    pub const SHELL_CACHE_HPA: usize = 0x8960_0000;
    /// hello app 映像 VA（cache 区 0x89000000 + 0x800000；assembler 经
    /// 内核共享中间表 U=1 R 直读该 VA 提交包内容到 store；launch 经
    /// checkout 物化到 MM 区块后 process_create 执行——D48 包启动路径）。
    pub const HELLO_CACHE_VA: usize = 0x8980_0000;
    /// hello 包内容提交长度（固定 32KiB：flat 镜像 + 尾部零填充——
    /// cache RAM 上电清零、无其它写入方；run.sh 前置校验镜像 < 32KiB）。
    pub const HELLO_LEN: usize = 0x8000;
    /// 崩溃 app 内容长度（64 零字节 = 全 unimp——首指令非法 → F1b 死亡转换）。
    pub const CRASH_LEN: usize = 64;
    /// pm → shell 的 go 魔数（payload[0..4]；创建 + 可写块映射后发送）。
    /// **FS-1（D51）**：payload[4..12] = 可写状态块 HPA u64 LE（J4 blktest
    /// 数据面参数）；payload[12..16] = **vfs 动态 pid u32 LE**——vfs 的
    /// 落位随模式不同（VERIFY = 首个空闲槽 5、NORMAL = slot 13），shell
    /// 的文件命令（cat/snapshot/rollback/…）经本字段确定请求目标。
    pub const J_GO_MAGIC: u32 = 0x4A00_0001;
    /// pm 命令：ps（shell → pm；payload[0]=8）。回复 [0]=8、[4..8]=err、
    /// [8..16]=条目数 u64；清单由 pm 打印（run.sh 判定行）。
    pub const CMD_PS: u8 = 8;
    /// pm 命令：run（shell / /bin/run → pm；payload[0]=9、[4..8]=app 标签
    /// u32）。**Task M1（D52）argv 透传**：payload[8..12]=argv_len u32、
    /// [12..16]=argv_off u32（argv 源块内 offset——argv 字节区 NUL 分隔；
    /// **Task M2（D52）** payload[16..24]=argv 源 HPA u64 LE——shell 直发
    /// = shell 自己的 W 块（SHELL_ARGV_OFF 起）、/bin/run 转发 = run 的 W
    /// 块；**数据面经共享块**：源块 → pm → app 块，禁止 IPC 消息流冒充
    /// argv；空 argv = len 0，run hello/crash 不带 argv 行为逐字不变）。
    /// 回复 [0]=9、[4..8]=err、[8..16]=pid u64。
    /// pm 流程：argv 校验（argc ≤ 16、区 ≤ 1KiB——违规 InvalidArg 结构化
    /// 回复）→ MM alloc 区块（owner=pm）→ **argv 块写入**（app 块 ARGV_OFF，
    /// CMD_LAUNCH 之前——checkout 只写 [0, len) 不触碰）→ assembler
    /// CMD_LAUNCH（checkout 物化 + process_create）→ watch(app) + 清单
    /// 记录 → 回复 shell。app 死亡后 pm 释放区块。
    pub const CMD_RUN: u8 = 9;
    /// assembler 命令：launch（pm → assembler；payload[0]=0x4A、
    /// [1]=which（0=hello/1=crash）、[4..12]=区块 HPA u64、
    /// [12..16]=大小 u32）。回复 [0]=0x4A、[4..8]=err、[8..16]=pid u64。
    pub const CMD_LAUNCH: u8 = 0x4A;
    /// app 标签（"hell"/"cras" 的 u32 LE）。
    pub const APP_HELLO: u32 = 0x6C6C_6568;
    pub const APP_CRASH: u32 = 0x7361_7263;
    /// **Task M2（D52）**：CMD_RUN 载荷 [16..24] = argv 源 HPA u64 LE
    /// （/bin/run 的 W 块 HPA——argv 字节区在其中；VERIFY 的 shell 直发
    /// 路径同带本字段 = shell 自己的 W 块 HPA，语义不变）。pm 据源 HPA
    /// 瞬映射读取（禁止 IPC 消息流冒充 argv）。
    /// **Task M1（D52）**：echo 命令 app 标签（"echo" 的 u32 LE）。
    pub const APP_ECHO: u32 = 0x6F68_6365;
    /// launch 目标序号（payload[1]）。
    pub const WHICH_HELLO: u8 = 0;
    pub const WHICH_CRASH: u8 = 1;
    /// **Task M1（D52）**：echo launch 目标序号。
    pub const WHICH_ECHO: u8 = 2;
    /// **Task M1（D52）**：echo 包内容长度（固定 64KiB：flat 镜像 + 尾部
    /// 零填充——RAM disk 上电清零、无其它写入方；run.sh 前置校验镜像
    /// < 64KiB）。app 链接布局末端 < 0x40010000（apps/linker.ld 静态断言
    /// 亦保证 < ARGV_OFF）。
    pub const ECHO_LEN: usize = 0x1_0000;
    /// **Task M1（D52）**：echo 平铺镜像在 RAM disk 的存放地址（run.sh
    /// loader 装配期装入；assembler j_prep 经内核共享中间表 U=1 RW 直读
    /// 提交到 store——HELLO 同款「装配期装入、运行期直读提交」包内容路径）。
    pub const ECHO_RAMDISK_VA: usize = 0x8A40_0000;
    // ---- Task M1（D52）argv 块协议（第三层 ABI 首段；与 crates/apps/
    // apps::cmd 的 ARGV_* 常量互指，两处必须一致）----
    /// app 块内 argv 块 offset（ARGV_OFF；VA = 0x4001F000）。布局 =
    /// |argc u32 LE|argv[0..argc] 指针（**绝对 VA**）u32 LE × argc|字符串
    /// 区 NUL 分隔|。pm 在 CMD_LAUNCH 之前写入（pm 根内 APP_VA_PM +
    /// ARGV_OFF）——checkout 只写 [0, len) 且 len ≤ ECHO_LEN 64KiB <
    /// ARGV_OFF，两区不重叠（apps/linker.ld 静态断言链接布局末端 <
    /// ARGV_OFF；不变量：argv 区不得与 checkout 区重叠）。
    pub const ARGV_OFF: usize = 0x1_F000;
    /// argv 区上限（1KiB；含头 + 指针数组 + 字符串区）。
    pub const ARGV_MAX: usize = 1024;
    /// argc 上限（pm 写入前校验；apps::cmd 读取时钳制）。
    pub const ARGC_MAX: usize = 16;
    /// shell 可写块内 argv 字节区 offset（SHELL_ARGV_OFF；VA = SHELL_W_VA
    /// + 0x1C000 = 0x4041C000——FS-1 布局空闲区：DATA_OFF 0x18000 起内容
    /// 上限 ≤ 0x3E00，[0x1C000, 0x1C400) 无其它占用方，已核实）。
    pub const SHELL_ARGV_OFF: usize = 0x1_C000;
    /// shell argv 字节区上限（1KiB；行输入 ≤ 255B，防御性钳制）。
    pub const SHELL_ARGV_MAX: usize = 1024;
    /// RESULT-1：最近一次 CMD_EXEC 子进程 status（u32 LE）。块内 offset
    /// 在 PATH_OFF 之下、典型栈顶之上；pm 经 `SHELL_W_VA_PM` 写入，
    /// apps-shell 经 `0x40000000 + LAST_STATUS_OFF` 读。F1b 死亡 = 255。
    pub const LAST_STATUS_OFF: usize = 0x13FF8;
    /// F1b / 绕协议死亡的 status 哨兵（非 0）。
    pub const LAST_STATUS_FAULT: u32 = 255;
    /// ENV-1：镜像/shell 块内 env 区（|count u32|`KEY=VAL\\0`…）。
    pub const ENV_OFF: usize = 0x2_0000;
    pub const ENV_MAX: usize = 1024;
    /// PIPE-1：app W 块 stdout 捕获头（flag u32 + len u32 + bytes）。
    pub const STDOUT_OFF: usize = 0x2_2000;
    pub const STDOUT_MAX: usize = 2048;
    /// PIPE-1：shell 块内捕获交接区（len u32 + bytes）。
    pub const PIPE_BUF_OFF: usize = 0x2_4000;
    /// CMD_EXEC flags bit0 = 捕获 stdout。
    pub const EXEC_FLAG_CAPTURE: u32 = 1;
    /// shell 可写状态块 VA（MM alloc 的 2MiB 区块，pm 经 map_block 映射进
    /// shell 根）：栈 + 读行缓冲/消息缓冲 + cwd 缓冲（布局见
    /// service_shell）。
    pub const SHELL_W_VA: usize = 0x4040_0000;
    /// shell 栈顶（shell_entry.S 设置；栈向下生长 16KiB）。
    /// **FS-1（D51）栈搬迁**：旧值 SHELL_W_VA + 0x4000（0x40404000）——
    /// 栈区 [0x40400000, 0x40404000) 与 vfs 协议的 store-IO 独占区
    /// （客户端区块 [0, 0x4000)）重叠，vfs 处理 lorefs 操作会破坏 shell
    /// 栈（架构裁决 2026-08-16）。新栈顶 = SHELL_W_VA + 0xC000
    /// （0x4040C000，向下生长至 0x40408000）——与行缓冲/消息缓冲
    /// [0x40404000, 0x40404200)（块内 offset 0x4000..0x4200，属协议区外）、
    /// PATH_OFF 0x14000、DATA_OFF 0x18000、blk 缓冲 offset 0x10000 均不
    /// 冲突。
    pub const SHELL_STACK_TOP: usize = SHELL_W_VA + 0xC000;
    /// pm 侧分配 shell 可写块的瞬时映射 VA（pm 根内空闲段）。
    pub const SHELL_W_VA_PM: usize = 0x5060_0000;
    /// pm 侧分配 app 区块的瞬时映射 VA（launch 的 checkout 数据面——
    /// assembler 经内核 map_block 把同一 HPA 映射进自身根后写 revision，
    /// store 经 MM map 把同一 HPA 映射进自身根物化内容）。
    pub const APP_VA_PM: usize = 0x5080_0000;
    /// assembler 侧 launch 的区块瞬时映射 VA（汇编器根内空闲段；写
    /// revision 用——store checkout 从该区块 offset 0 读 revision）。
    pub const APP_VA_ASM: usize = 0x5060_0000;
}

/// Task M2（D52）+ **Task M5（D55，E1 槽自描述头）**：/bin 命令族协议与
/// 镜像布局（service_pm / crates/apps / run.sh 互指）。
///
/// 命令集 = 35。**BIN-LORE**：镜像源 = FAT `/disk/bin/<name>`（宿主目录
/// 经 fatimg --from-dir 打进 raw）。`bin_fill` = vfs READ `/disk/bin/<n>`
/// → WRITE `/bin/<n>`（lorefs）。不再用 cache 槽 / 槽头。镜像上限 =
/// [`IMAGE_CAP`] = [`FS_CONTENT_MAX`]。
///
/// /bin 树（lorefs）：pm 在 NORMAL boot（vfs GO 之后、assembler/shell
/// 之前）填充。exec 链：shell vfs STAT `/bin/<cmd>`
/// （PATH 查找）→ pm CMD_EXEC：j_mm_alloc 镜像块 → vfs READ（镜像块 =
/// 客户端区块，内容落 DATA_OFF——vfs 既有语义；pm 拷贝至块 offset 0 =
/// 链接 VA 0x40000000 起点）→ argv 写入镜像块 ARGV_OFF（M1
/// write_argv_block）→ j_mm_alloc W 块（vfs 客户端数据面）→ 先分配后
/// 创建 → process_create(镜像块) → map_block(app, 0x40400000, W块, RW)
/// → cap grant FS_READ|FS_WRITE → watch → GO → 回复 pid → shell 前台
/// 探针等待退出。命令退出 = apps::cmd exit_protocol → pm 退出协议 →
/// 两区块归还（j_app_freed 扩展）；崩溃 = F1b 死亡记录 → pm 失效 +
/// 区块回收 + shell 继续。区块账：NORMAL 稳态 6/8 → exec 峰值 8/8
/// （镜像+W）→ 退出回 6/8；`run <app>` 的 app 区块复用 /bin/run 的
/// W 块（行级核算见 service_pm handle_exec/handle_run 注释）。
pub mod bin_protocol {
    /// pm 命令：exec（shell → pm；payload[0]=CMD_EXEC、[4..8]=命令名 tag
    /// u32、[8..12]=argv_len u32、[12..16]=argv_off u32——argv 字节区在
    /// **shell 可写块**（SHELL_ARGV_OFF，M1 同款）。回复 [0]=10、
    /// [4..8]=err、[8..16]=pid u64。pm 流程见模块头（vfs READ → 镜像块
    /// → argv → W 块 → create → map → grant → watch → GO → 回复）。
    pub const CMD_EXEC: u8 = 10;
    /// pm → 命令 app 的 go 魔数（payload[0..4]；[4..12]=W 块 HPA u64 LE
    /// ——vfs/blk 数据面参数 + /bin/run 的 CMD_RUN argv 源；M1 汇编器
    /// launch 路径的 echo 无 W 块 → HPA=0）。
    pub const EXEC_GO_MAGIC: u32 = 0x4E00_0001;
    /// 命令 app 的 W 块 VA（pm 经 map_block 映射进 app 根；vfs 客户端
    /// 区块：path @ PATH_OFF、内容 @ DATA_OFF——shell 同款布局；blk
    /// 缓冲 @ offset 0x10000；run 的 argv 转发区 @ SHELL_ARGV_OFF）。
    pub const APP_W_VA: usize = 0x4040_0000;
    /// 镜像上限（= FS_CONTENT_MAX。BIN-LORE 取消槽头，不再减 8）。
    pub const IMAGE_CAP: usize = super::vfs_protocol::FS_CONTENT_MAX;

    /// 命令名 tag（4 字节标签，u32 LE；与 [`BIN_APPS`] 表互指——shell
    /// 按命令行字符串查表、pm 按 tag 查表）。
    pub const TAG_ECHO: u32 = 0x6F68_6365; // "echo"
    pub const TAG_LS: u32 = 0x2020_736C; // "ls  "
    pub const TAG_CAT: u32 = 0x2074_6163; // "cat "
    pub const TAG_MKDIR: u32 = 0x6964_6B6D; // "mkdi"
    pub const TAG_RM: u32 = 0x2020_6D72; // "rm  "
    pub const TAG_WRITE: u32 = 0x7469_7277; // "writ"
    pub const TAG_PS: u32 = 0x2020_7370; // "ps  "
    pub const TAG_SNAPSHOT: u32 = 0x7061_6E73; // "snap"
    pub const TAG_ROLLBACK: u32 = 0x6C6C_6F72; // "roll"
    pub const TAG_CAPS: u32 = 0x7370_6163; // "caps"
    pub const TAG_BLKTEST: u32 = 0x746B_6C62; // "blkt"
    pub const TAG_RUN: u32 = 0x206E_7572; // "run "
    /// **Task W1**：ws（workspace 管理命令；第 13 槽——12 槽已满，加新槽）。
    pub const TAG_WS: u32 = 0x2020_7377; // "ws  "
    /// **Task Shell-app（D54）**：shell（第 14 槽；名前 4 字节 "shel"）。
    pub const TAG_SHELL: u32 = 0x6C65_6873; // "shel"
    /// **Task M5（D55）**：wc（第 15 槽；"wc  "）。
    pub const TAG_WC: u32 = 0x2020_6377; // "wc  "
    /// **Task M6**：touch（第 16 槽；"touc"）。
    pub const TAG_TOUCH: u32 = 0x6375_6F74; // "touc"
    /// **Task M6**：pwd（第 17 槽；"pwd "）。
    pub const TAG_PWD: u32 = 0x2064_7770; // "pwd "
    /// **Task M6**：clear（第 18 槽；"clea"）。
    pub const TAG_CLEAR: u32 = 0x6165_6C63; // "clea"
    /// **Task M6**：sleep（第 19 槽；"slee"）。
    pub const TAG_SLEEP: u32 = 0x6565_6C73; // "slee"
    /// **Task M6**：cmp（第 20 槽；"cmp "）。
    pub const TAG_CMP: u32 = 0x2070_6D63; // "cmp "
    /// **Task M6**：blake3sum（第 21 槽；"blak"；≠ TAG_BLKTEST "blkt"）。
    pub const TAG_BLAKE3SUM: u32 = 0x6B61_6C62; // "blak"
    /// **Task M6**：find（第 22 槽；"find"）。
    pub const TAG_FIND: u32 = 0x646E_6966; // "find"
    /// **Task M6**：cp（第 23 槽；"cp  "）。
    pub const TAG_CP: u32 = 0x2020_7063; // "cp  "
    /// **Task M6**：mv（第 24 槽；"mv  "）。
    pub const TAG_MV: u32 = 0x2020_766D; // "mv  "
    /// **Task M8-1**：head（第 25 槽；"head"）。
    pub const TAG_HEAD: u32 = 0x6461_6568; // "head"
    /// **Task M8-1**：tail（第 26 槽；"tail"）。
    pub const TAG_TAIL: u32 = 0x6C69_6174; // "tail"
    /// **Task M8-3**：grep（第 27 槽；"grep"）。
    pub const TAG_GREP: u32 = 0x7065_7267; // "grep"
    /// **Task M8-3**：test（第 28 槽；"test"）。
    pub const TAG_TEST: u32 = 0x7473_6574; // "test"
    /// **Task M7**：lore（第 29 槽；"lore"）。
    pub const TAG_LORE: u32 = 0x6572_6F6C; // "lore"
    /// **Task M7**：netstat（第 30 槽；"nets"）。
    pub const TAG_NETSTAT: u32 = 0x7374_656E; // "nets"
    /// **Task M8-4**：sort（第 31 槽；"sort"）。
    pub const TAG_SORT: u32 = 0x7472_6F73; // "sort"
    /// **Task M8-4**：uniq（第 32 槽；"uniq"）。
    pub const TAG_UNIQ: u32 = 0x7169_6E75; // "uniq"
    /// **Task M8-5**：dd（第 33 槽；"dd  "）。
    pub const TAG_DD: u32 = 0x2020_6464; // "dd  "
    /// **Task M8-6**：tr（第 34 槽；"tr  "）。
    pub const TAG_TR: u32 = 0x2020_7274; // "tr  "
    /// **Task M8-6**：cut（第 35 槽；"cut "）。
    pub const TAG_CUT: u32 = 0x2074_7563; // "cut "

    /// 名前 4 字节 tag（不足右侧空格补齐；与 TAG_* / run.sh 派生同规则）。
    pub fn tag_from_name(name: &str) -> u32 {
        let b = name.as_bytes();
        let mut t = [b' '; 4];
        let n = b.len().min(4);
        t[..n].copy_from_slice(&b[..n]);
        u32::from_le_bytes(t)
    }

    /// /bin 命令表条目（tag ↔ 显示名）。镜像在 FAT `/disk/bin/<name>`。
    pub struct BinApp {
        pub tag: u32,
        pub name: &'static str,
    }

    /// 35 命令（顺序与 run.sh `name:path` 列表互指；投递 = `/disk/bin`）。
    pub const BIN_APPS: &[BinApp] = &[
        BinApp {
            tag: TAG_ECHO,
            name: "echo",
        },
        BinApp {
            tag: TAG_LS,
            name: "ls",
        },
        BinApp {
            tag: TAG_CAT,
            name: "cat",
        },
        BinApp {
            tag: TAG_MKDIR,
            name: "mkdir",
        },
        BinApp {
            tag: TAG_RM,
            name: "rm",
        },
        BinApp {
            tag: TAG_WRITE,
            name: "write",
        },
        BinApp {
            tag: TAG_PS,
            name: "ps",
        },
        BinApp {
            tag: TAG_SNAPSHOT,
            name: "snapshot",
        },
        BinApp {
            tag: TAG_ROLLBACK,
            name: "rollback",
        },
        BinApp {
            tag: TAG_CAPS,
            name: "caps",
        },
        BinApp {
            tag: TAG_BLKTEST,
            name: "blktest",
        },
        BinApp {
            tag: TAG_RUN,
            name: "run",
        },
        BinApp {
            tag: TAG_WS,
            name: "ws",
        },
        BinApp {
            tag: TAG_SHELL,
            name: "shell",
        },
        BinApp {
            tag: TAG_WC,
            name: "wc",
        },
        BinApp {
            tag: TAG_TOUCH,
            name: "touch",
        },
        BinApp {
            tag: TAG_PWD,
            name: "pwd",
        },
        BinApp {
            tag: TAG_CLEAR,
            name: "clear",
        },
        BinApp {
            tag: TAG_SLEEP,
            name: "sleep",
        },
        BinApp {
            tag: TAG_CMP,
            name: "cmp",
        },
        BinApp {
            tag: TAG_BLAKE3SUM,
            name: "blake3sum",
        },
        BinApp {
            tag: TAG_FIND,
            name: "find",
        },
        BinApp {
            tag: TAG_CP,
            name: "cp",
        },
        BinApp {
            tag: TAG_MV,
            name: "mv",
        },
        BinApp {
            tag: TAG_HEAD,
            name: "head",
        },
        BinApp {
            tag: TAG_TAIL,
            name: "tail",
        },
        BinApp {
            tag: TAG_GREP,
            name: "grep",
        },
        BinApp {
            tag: TAG_TEST,
            name: "test",
        },
        BinApp {
            tag: TAG_LORE,
            name: "lore",
        },
        BinApp {
            tag: TAG_NETSTAT,
            name: "netstat",
        },
        BinApp {
            tag: TAG_SORT,
            name: "sort",
        },
        BinApp {
            tag: TAG_UNIQ,
            name: "uniq",
        },
        BinApp {
            tag: TAG_DD,
            name: "dd",
        },
        BinApp {
            tag: TAG_TR,
            name: "tr",
        },
        BinApp {
            tag: TAG_CUT,
            name: "cut",
        },
    ];
}

/// service-blk 块设备服务协议（Task J4，D50；service_blk.rs / service_pm /
/// service_shell / run.sh 互指）。
///
/// RAM disk 块设备层（FS 无关地基，不预设 FS 格式）：专用区域
/// 0x8A000000..0x8C000000（32MiB，hivebase 分配器预留 + A guest G 阶段
/// 恒等 RW + 内核 VS 根 U=1 RW——服务 VU 直读直写数据面）。块 = 512B，
/// 32MiB = 65536 块，**块号寻址**（无目录/文件/inode 语义——FS 待用户设计）。
///
/// 数据面（禁止 IPC 消息流冒充）：客户端（shell）经 MM alloc 的共享区块
/// 承载 512B 缓冲（块内 offset 由请求携带）；服务经 MM map 命令把该区块
/// HPA 映射进自身根（SCRATCH_VA）后逐字节搬运——read = RAM disk VA →
/// 共享块、write = 共享块 → RAM disk VA。越界块号 → 结构化错误。
///
/// 服务形态（与 exec/shell 同模式，D46/D49）：映像 QEMU loader 装入共享
/// cache 区 0x89A00000（R|X），pm 经 process_create 运行期创建（slot 11）；
/// 可写状态块经 MM alloc/map_block(0x40400000, RW)（J4 裁决：用 J 相位
/// 释放的 G botX 块）；boot 时注册 IPC-REG 进程 provider「blk 」（D42
/// 统一键空间）；退出走 pm 协议（批准时撤销 watch → 无死亡记录）。
pub mod blk_protocol {
    /// service-blk well-known pid（D50；slot 11——J4 在填充进程 + shell
    /// 存活时创建，确定性落入本槽，见 service_pm j_scenario）。
    pub const BLK_PID: usize = 11;
    /// blk 映像 HPA（共享包 cache 区 0x89000000 + 0xA00000；run.sh loader
    /// 装配期装入；pm 经 process_create(源=cache 区 HPA, R|X) 运行期创建）。
    pub const BLK_CACHE_HPA: usize = 0x89A0_0000;
    /// 命令 1：read（块号, 目标共享块 HPA, 块内 offset）——RAM disk →
    /// 共享块。请求 [4..12]=块号 u64 LE、[12..20]=HPA u64 LE、
    /// [20..24]=offset u32 LE、[24..28]=disk_id u32 LE（0=RAM disk，
    /// 1=virtio-blk FAT，2=virtio-blk lore；旧客户端清零 = 盘 0）。
    /// 回复 [0]=1、[4..8]=err、[8..16]=搬运字节数。
    pub const CMD_READ: u8 = 1;
    /// 命令 2：write（块号, 源共享块 HPA, 块内 offset）——共享块 →
    /// RAM disk。请求/回复布局同 read。FS-FAT-W：盘 1 走 virtio OUT。
    pub const CMD_WRITE: u8 = 2;
    /// 命令 3：size。请求 [4..8]=disk_id u32 LE（旧客户端清零 = 盘 0）。
    /// 回复 [0]=3、[4..8]=err、[8..16]=块总数 u64、[16..24]=块字节数 u64。
    /// 盘 1 的块总数 = virtio-blk config capacity，不猜 64MiB。
    pub const CMD_SIZE: u8 = 3;
    /// RAM disk（disk_id 缺省 / 旧客户端）。
    pub const DISK_RAM: u32 = 0;
    /// virtio-blk 第二盘（FAT `/disk`）。
    pub const DISK_VIRTIO: u32 = 1;
    /// CMD_READ/WRITE 的 disk_id 偏移。
    pub const DISK_ID_OFF_RW: usize = 24;
    /// CMD_SIZE 的 disk_id 偏移。
    pub const DISK_ID_OFF_SIZE: usize = 4;
    /// 命令 4：shutdown（pm → blk）——blk 走 pm 退出协议
    /// （exit_request → 批准 → 内核 exit；批准等待期间继续服务 1-3）。
    pub const CMD_SHUTDOWN: u8 = 4;
    /// RAM disk 数据面 VA（与 sos-kernel mmu.rs RAMDISK_VBASE 互指）——
    /// 内核共享中间表 U=1 RW 映射进全部 VU 进程根，服务直读直写。
    pub const RAMDISK_VBASE: usize = 0x8A00_0000;
    /// RAM disk 大小（32MiB）。
    pub const RAMDISK_VSIZE: usize = 0x0200_0000;
    /// 块大小（512B，D50）。
    pub const BLOCK_SIZE: usize = 512;
    /// 块总数（32MiB / 512B = 65536）。
    pub const BLOCK_COUNT: usize = RAMDISK_VSIZE / BLOCK_SIZE;
    /// 服务自注册的进程 provider 名（"blk " 的 u32 LE；D42 统一键空间）。
    pub const NAME_BLK: u32 = 0x206B_6C62;
    /// blk 可写状态块 VA（MM alloc 的 2MiB 区块，pm 经 map_block 映射进
    /// blk 根）：栈 0x40400000..0x40404000（16KiB，向下生长）、recv/send
    /// 消息缓冲 0x40404100 起（各 40B）。
    pub const BLK_W_VA: usize = 0x4040_0000;
    /// blk 栈顶（blk_entry.S 设置；栈向下生长 16KiB）。
    pub const BLK_STACK_TOP: usize = BLK_W_VA + 0x4000;
    /// pm 侧分配 blk 可写块的瞬时映射 VA（pm 根内空闲段；仅 pm 记账用）。
    pub const BLK_W_VA_PM: usize = 0x50A0_0000;
    /// blk 侧共享客户端区块的瞬时映射 VA（MM map 数据面；与可写块 VA
    /// 不重叠——可写块在用户区 0x40400000，本 VA 在 0x50C00000 段；避开
    /// store/pm 的 0x50600000 段瞬时 VA 复用）。
    pub const SCRATCH_VA: usize = 0x50C0_0000;
    /// pm → blk 的 go 魔数（payload[0..4]；创建 + 可写块映射后发送）。
    /// FS-BLK：`[4..12]=W_GPA` u64 LE（QueuePFN 用；旧 GO 未写 = 0 →
    /// 跳过 virtio init，盘 1 → [`ERR_INVALID_ARG`]）。
    pub const GO_MAGIC: u32 = 0x4B00_0001;
    /// 服务错误码（0=Success；结构化，禁止空结果吞没）。
    pub const ERR_SUCCESS: u32 = 0;
    /// 块号越界（盘 0：≥ 65536；盘 1：≥ virtio capacity）。
    pub const ERR_OUT_OF_RANGE: u32 = 1;
    /// 参数非法（共享块映射失败 / offset + 512 > 2MiB / 未知 disk_id /
    /// 盘 1 未初始化）。
    pub const ERR_INVALID_ARG: u32 = 2;
    /// 曾用于盘 1 只读锁（FS-BLK/FS-FAT）。FS-FAT-W 后盘 1 可写；码保留。
    pub const ERR_READ_ONLY: u32 = 3;

    /// 从请求载荷取 disk_id（零兼容：全零载荷 → 盘 0）。
    /// host 单测用；guest 路径必须走 volatile `payload_u32`。
    pub fn disk_id(cmd: u8, payload: &[u8; 32]) -> u32 {
        let off = if cmd == CMD_SIZE {
            DISK_ID_OFF_SIZE
        } else {
            DISK_ID_OFF_RW
        };
        u32::from_le_bytes([
            payload[off],
            payload[off + 1],
            payload[off + 2],
            payload[off + 3],
        ])
    }
}

#[cfg(test)]
mod blk_disk_id_tests {
    use super::blk_protocol::{
        disk_id, CMD_READ, CMD_SIZE, CMD_WRITE, DISK_ID_OFF_RW, DISK_ID_OFF_SIZE, DISK_RAM,
        DISK_VIRTIO,
    };

    #[test]
    fn disk_id_zero_compat() {
        let p = [0u8; 32];
        assert_eq!(disk_id(CMD_READ, &p), DISK_RAM);
        assert_eq!(disk_id(CMD_WRITE, &p), DISK_RAM);
        assert_eq!(disk_id(CMD_SIZE, &p), DISK_RAM);
    }

    #[test]
    fn disk_id_rw_at_24_size_at_4() {
        let mut p = [0u8; 32];
        p[DISK_ID_OFF_RW..DISK_ID_OFF_RW + 4].copy_from_slice(&DISK_VIRTIO.to_le_bytes());
        assert_eq!(disk_id(CMD_READ, &p), DISK_VIRTIO);
        assert_eq!(disk_id(CMD_WRITE, &p), DISK_VIRTIO);
        assert_eq!(disk_id(CMD_SIZE, &p), DISK_RAM);
        p[DISK_ID_OFF_SIZE..DISK_ID_OFF_SIZE + 4].copy_from_slice(&DISK_VIRTIO.to_le_bytes());
        assert_eq!(disk_id(CMD_SIZE, &p), DISK_VIRTIO);
    }
}

/// service-net 网络渠道服务协议（Task H，D16/D26/R7；service_net.rs /
/// service_pm / net_test.rs / net crate / run.sh 互指）。
///
/// 渠道协议（R7 裁决 2026-08-15 后的数据面形态）：
/// - 命令：CMD_SEND(1)/CMD_RECV(2)/CMD_METRICS(3)/CMD_SWITCH(4)/CMD_SHUTDOWN(5)。
/// - GO（pm → net）：payload[0..4]=GO_MAGIC、[4..8]=初始渠道 id u32
///   （CHANNEL_VIRTIO=1 / CHANNEL_SIMULATED=2）、[8..16]=DMA 块 HPA u64 LE。
/// - **帧数据面（R7）**：客户端块 HPA 在 net 创建后由 pm 经内核 map_block
///   **预映射**进 net 根（NET_SCRATCH_VA——R7 裁决：MM 在 H 时刻已死，
///   服务不再走 MM CMD_MAP/SCRATCH 流程；请求里的 HPA 参数保留但服务侧
///   以预映射 VA 为准）。CMD_SEND 请求 [4..12]=客户端块 HPA u64 LE、
///   [12..16]=块内 offset u32 LE、[16..20]=帧长 u32 LE——服务从
///   NET_SCRATCH_VA + offset 拷贝帧字节（IPC payload 只带元数据，禁止
///   消息流冒充帧数据面）。CMD_RECV 请求同布局（[16..20]=缓冲上限 u32）——
///   服务收到帧后写回 NET_SCRATCH_VA + offset，回复 [8..16]=帧长 u64 LE。
/// - CMD_SWITCH 请求 [4..8]=目标渠道 id——**热切换驱动**（app 零修改：
///   渠道选择在服务侧，GO 语义两轮相同，D26）。
/// - CMD_METRICS：无参数；回复 [4..8]=err、[8..16]=throughput_bps u64、
///   [16..24]=rx_bytes u64、[24..28]=rx_frames u32；完整指标行
///   由服务日志打印（run.sh 判定）。
/// - CMD_SHUTDOWN（pm → net）：走 pm 退出协议（批准等待期间继续服务 1-4，
///   blk 同款 D43 teardown 可读）。
/// - 服务错误码：ERR_NOT_READY=1（帧未到，重试）、ERR_INVALID_ARG=2、
///   ERR_BAD_CHANNEL=3、ERR_DEVICE=4、ERR_BUF_TOO_SMALL=5。
///
/// 服务形态（与 exec/shell/blk 同模式，D46/D49/D50）：映像 QEMU loader 装入
/// 共享 cache 区 0x89C00000（R|X）；可写状态块 + DMA 块（virtio 环/缓冲 +
/// simulated 回环缓冲）经 pm alloc + map_block（R7 阶段 1 六分配，区块池
/// 数学见 service_pm h_scenario 头注释）；boot 注册 IPC-REG 进程 provider
/// 「net 」；退出走 pm 协议（批准时撤销 watch → 无死亡记录）。
pub mod net_protocol {
    /// service-net well-known pid（D16/R7；slot 12——H 场景以 8 填充进程占
    /// slot 2/5/6/7/8/9/10/11 后创建，确定性落入本槽，见 service_pm
    /// h_scenario；MAX_PROCS 13）。
    pub const NET_PID: usize = 12;
    /// net 映像 HPA（共享包 cache 区 0x89000000 + 0xC00000；run.sh loader
    /// 装配期装入；pm 经 process_create(源=cache 区 HPA, R|X) 运行期创建）。
    pub const NET_CACHE_HPA: usize = 0x89C0_0000;
    /// net-test app 映像 HPA（cache 区 + 0xE00000；两轮渠道同一二进制）。
    pub const APP_CACHE_HPA: usize = 0x89E0_0000;
    /// 命令 1：send（帧从客户端块 → 渠道 TX）。
    pub const CMD_SEND: u8 = 1;
    /// 命令 2：recv（渠道 RX → 客户端块）。
    pub const CMD_RECV: u8 = 2;
    /// 命令 3：metrics（当前渠道累计指标）。
    pub const CMD_METRICS: u8 = 3;
    /// 命令 4：switch（热切换驱动）。
    pub const CMD_SWITCH: u8 = 4;
    /// 命令 5：shutdown（pm → net：走 pm 退出协议）。
    pub const CMD_SHUTDOWN: u8 = 5;
    /// 渠道 id：virtio（真实设备 + 宿主 echo helper 往返）。
    pub const CHANNEL_VIRTIO: u32 = 1;
    /// 渠道 id：simulated（内部回环 + token bucket 限速）。
    pub const CHANNEL_SIMULATED: u32 = 2;
    /// pm → net 的 go 魔数（payload[0..4]；创建 + 三块映射后发送）。
    pub const GO_MAGIC: u32 = 0x4C00_0001;
    /// pm → app 的 go 魔数（payload[0..4]；两轮相同——GO 语义两轮相同，D26）。
    pub const APP_GO_MAGIC: u32 = 0x4C00_0002;
    /// app → pm 的轮次结果魔数。完整 32-byte payload 布局由下方 codec 持有。
    pub const APP_RESULT_MAGIC: u32 = 0x4C00_0003;
    /// app 结果：magic[0..4]、round_ok[4..8]、throughput_bps[8..16]、
    /// rx_frames[16..20]、echo_samples[20..24]、avg_ticks[24..32]。
    /// 固定帧长下 rx_bytes = rx_frames × FRAME_LEN，不占第二个 wire 字段。
    pub fn encode_app_result(
        payload: &mut [u8; 32],
        round_ok: u32,
        throughput_bps: u64,
        rx_frames: u32,
        echo_samples: u32,
        avg_ticks: u64,
    ) {
        payload[0..4].copy_from_slice(&APP_RESULT_MAGIC.to_le_bytes());
        payload[4..8].copy_from_slice(&round_ok.to_le_bytes());
        payload[8..16].copy_from_slice(&throughput_bps.to_le_bytes());
        payload[16..20].copy_from_slice(&rx_frames.to_le_bytes());
        payload[20..24].copy_from_slice(&echo_samples.to_le_bytes());
        payload[24..32].copy_from_slice(&avg_ticks.to_le_bytes());
    }

    /// 从 ecall 后的消息缓冲读取结果；逐字节 volatile 保留 PM 对跨 ecall
    /// 缓冲的真实加载纪律，且不依赖 payload 的 u32/u64 对齐。
    pub fn decode_app_result(payload: &[u8; 32]) -> Option<(u32, u64, u64, u32, u64)> {
        fn word(payload: &[u8; 32], offset: usize) -> u32 {
            let mut bytes = [0; 4];
            for (i, byte) in bytes.iter_mut().enumerate() {
                // SAFETY: callers below use only offsets whose four bytes fit in payload.
                *byte = unsafe { core::ptr::read_volatile(payload.as_ptr().add(offset + i)) };
            }
            u32::from_le_bytes(bytes)
        }
        fn double_word(payload: &[u8; 32], offset: usize) -> u64 {
            u64::from(word(payload, offset)) | (u64::from(word(payload, offset + 4)) << 32)
        }
        if word(payload, 0) != APP_RESULT_MAGIC {
            return None;
        }
        let frames = word(payload, 16);
        Some((
            word(payload, 4),
            u64::from(frames) * FRAME_LEN as u64,
            double_word(payload, 8),
            word(payload, 20),
            double_word(payload, 24),
        ))
    }
    /// 服务自注册的进程 provider 名（"net " 的 u32 LE；D42 统一键空间）。
    pub const NAME_NET: u32 = 0x2074_656E;
    /// net 可写状态块 VA（MM alloc 区块，pm 经 map_block 映射进 net 根）：
    /// 栈 0x40400000..0x40404000（16KiB，向下生长）、recv/reply 消息缓冲、
    /// 驱动状态区 0x40420000 起（virtio/simulated driver 实例 + 帧临时缓冲）。
    pub const NET_W_VA: usize = 0x4040_0000;
    /// net 栈顶（net_entry.S 设置；栈向下生长 16KiB）。
    pub const NET_STACK_TOP: usize = NET_W_VA + 0x4000;
    /// net DMA 块 VA（MM alloc 区块，pm 经 map_block 映射进 net 根）：
    /// virtio 描述符/avail/used 环 + RX/TX 帧缓冲池（布局见 net crate
    /// virtio::DESC_TX_OFF 等——设备 DMA 区，寄存器写 HPA）。
    pub const NET_DMA_VA: usize = 0x40A0_0000;
    /// net 根内对客户端块（app 块）的**预映射 VA**（R7：pm 在 net 创建后
    /// GO 前经内核 map_block 预映射，服务 CMD_SEND/RECV 直接经本 VA 搬运——
    /// MM 在 H 时刻已死，不再走 MM CMD_MAP/SCRATCH 流程）。
    pub const NET_SCRATCH_VA: usize = 0x40C0_0000;
    /// net-test app 可写块 VA（MM alloc 区块，pm 经 map_block 映射进 app 根）：
    /// 栈 0x40400000..0x40404000、recv/reply 缓冲、帧缓冲 0x40408000
    /// （发送区）/ 0x4040A000（接收区）。
    pub const APP_W_VA: usize = 0x4040_0000;
    /// app 栈顶（app entry 设置；栈向下生长 16KiB）。
    pub const APP_STACK_TOP: usize = APP_W_VA + 0x4000;
    /// app 块内帧发送区偏移（8 × 1024B = 8KiB）。
    pub const APP_TX_OFF: usize = 0x8000;
    /// app 块内帧接收区偏移（8 × 1024B）。
    pub const APP_RX_OFF: usize = 0xA000;
    /// 每轮帧数（8 帧——simulated 队列容量 = SIM_QUEUE_CAP 8）。
    pub const FRAMES_PER_ROUND: usize = 8;
    /// 帧总长（14B 以太头 + 1010B payload；与 net_echo.py 定长帧互指）。
    pub const FRAME_LEN: usize = 1024;
    /// EtherType（POC 私有 L2 协议标签，Deferred ③：真实 IP 栈另立）。
    pub const ETHERTYPE_POC: u16 = 0x88B5;
    /// 服务错误码（0=Success；结构化）。
    pub const ERR_SUCCESS: u32 = 0;
    /// 帧未就绪（recv 无帧/限速未到——调用方重试）。
    pub const ERR_NOT_READY: u32 = 1;
    /// 参数非法（offset/长度越界等）。
    pub const ERR_INVALID_ARG: u32 = 2;
    /// 未知渠道 id。
    pub const ERR_BAD_CHANNEL: u32 = 3;
    /// 设备错误（virtio 初始化/发送确认失败）。
    pub const ERR_DEVICE: u32 = 4;
    /// 缓冲不足（帧大于缓冲上限）。
    pub const ERR_BUF_TOO_SMALL: u32 = 5;

    #[cfg(test)]
    mod result_tests {
        use super::*;

        #[test]
        fn result_roundtrip_uses_exact_message_payload_and_preserves_u64_metrics() {
            let mut msg = shared::Message::new();
            assert_eq!(core::mem::size_of::<shared::Message>(), 40);
            assert_eq!(msg.payload.len(), 32);
            let throughput = u64::MAX - 7;
            let average = 0xF123_4567_89AB_CDEF;
            encode_app_result(&mut msg.payload, 0, throughput, 8, 8, average);
            assert_eq!(&msg.payload[24..32], &average.to_le_bytes());
            assert_eq!(
                decode_app_result(&msg.payload),
                Some((0, 8 * FRAME_LEN as u64, throughput, 8, average))
            );
        }

        #[test]
        fn result_failure_empty_samples_and_real_zero_average_stay_distinct() {
            let mut payload = [0; 32];
            encode_app_result(&mut payload, 3, 17, 0, 0, 0);
            assert_eq!(decode_app_result(&payload), Some((3, 0, 17, 0, 0)));
            encode_app_result(&mut payload, 0, 23, 1, 1, 0);
            assert_eq!(
                decode_app_result(&payload),
                Some((0, FRAME_LEN as u64, 23, 1, 0))
            );
            payload[0] ^= 1;
            assert_eq!(decode_app_result(&payload), None);
        }
    }
}

/// service-vfs 虚拟文件系统服务协议（Task FS-1，D51/D52；service_vfs.rs /
/// service_pm / service_shell / run.sh 互指）。
///
/// 架构（D51 方案 C + FS-VFS）：路径经 `crates/fs` `match_mount` +
/// `walk`（Linux VFS：path_init → link_path_walk 的用户态对应；契约 =
/// 虚拟 Inode，无 dentry/file）。`/` = lorefs、`/tmp` = tmpfs、`/disk`
/// FAT 后置（FS-FAT）。快照/回滚 = lore 分支，不进 Inode。
/// 接口面 = IPC 协议 + 共享块数据面（零新 syscall）；vfs ↔ store 经 IPC
/// （后端单一所有者 = store 不变——lorefs 对象只经 store 既有命令
/// commit/checkout/branch/branch-tip/history 存取）。
///
/// 服务形态：**镜像无静态槽**（cache 区 8 槽与内核 guest 区 16 块均已满，
/// 行级核实 2026-08-16）——flat 镜像由 run.sh 装入 RAM disk 未用区
/// 0x8A200000（blktest 仅用块 42，无冲突），pm 运行期复制进 MM 池块
/// （内核 guest 区 HPA → process_create RWX 映射 → .bss 可写）后创建，
/// = D46「运行期从存储装载程序」+ D50 RAM disk 数据面的组合延伸。
/// vfs 合计恰好 1 个 MM 块（镜像块兼作全部可写状态：64KiB 链接栈 +
/// 1MiB bump 堆 + tmpfs——不占独立可写块）。
///
/// 数据面（请求 payload 布局，全部 32B 内）：
/// `[0]=cmd`、`[4..12]=客户端区块 HPA u64 LE`、`[12..16]=path 块内
/// offset u32 LE`、`[16..20]=path 长 u32 LE`、`[20..24]=data 块内
/// offset u32 LE`、`[24..28]=data 长 u32 LE`、`[28..32]=READ/WRITE
/// offset u32 LE`（FS-2 读 / FS-3 写；LS/STAT 不读）。路径与内容字节在客户端
/// 区块（vfs 经 MM map 映射进自身根的 [`SCRATCH_VA`] 后读写，与
/// store/blk 同款共享块数据面；禁止 IPC 消息流冒充内容）。
///
/// 客户端区块内布局约定（vfs_protocol 定义、客户端遵守）：
/// - `[0x0..STORE_IO_SIZE)`：vfs ↔ store 数据面（E4 ①b 起 48KiB；store
///   协议内容硬编码 offset 0）。AD-3 `/bin/shell` 镜像块即客户端块，
///   `.text` 落在本区——vfs `StoreIpc` 对每次 store 往返 save/restore
///   本区（见 service_vfs），否则 FS-4 STAT checkout 会盖掉 execute_line。
/// - `[PATH_OFF..)`：路径字节；`[DATA_OFF..)`：内容/ls 结果字节。
///
/// 回复：`[0]=命令回显、[4..8]=err、[8..16]=值 0、[16..24]=值 1`
/// （READ：值 0 = **本次返回字节数**；STAT：kind / 字节数（FS-4，目录 0）；
/// LS：结果字节数；SNAPSHOT：分支 tip seq/0）。
///
/// 错误码（结构化，禁止空结果吞没）：0=Success、1=ENOENT、2=EISDIR、
/// 3=ENOTDIR、4=EEXIST、5=ENOSPC、6=EINVAL 路径、7=CapDenied
/// （pm cap_query 无 FS_READ/FS_WRITE——D40③ 同款访问点拦截）、
/// 8=InvalidArg（区块/长度非法）、9=Store（下层 store 错误，值 1 = store
/// 错误码）、10=ENAMETOOLONG。
pub mod vfs_protocol {
    /// service-vfs well-known pid（D51；NORMAL = slot 13——MAX_PROCS 14
    /// 下以填充进程占 12 后确定性落位。VERIFY 中 vfs 由 pm 的 FS 场景在
    /// shell 退出后驱动（彼时槽位/区块预算方才可行，见 service_pm
    /// fs_scenario 头注释），不与 shell 交互——shell 的文件命令在 vfs
    /// 缺席时可见降级，见 service_shell）。
    pub const VFS_PID: usize = 13;
    /// vfs 镜像在 RAM disk 的存放地址（HPA = VA；run.sh 装配期装入）。
    pub const VFS_RAMDISK_VA: usize = 0x8A20_0000;
    /// vfs 镜像运行期复制上限（字节；run.sh 前置校验镜像 < 本值——与
    /// HELLO_LEN 同款纪律。flat 镜像只含 text/rodata/data，.bss 由
    /// entry.S 清零）。
    pub const VFS_IMAGE_LEN: usize = 0x4_0000;
    /// vfs ↔ store 数据面在客户端区块内的独占区（[0, 0xC000)，48KiB；
    /// E4 ①b：抬到 48KiB 以容纳 ENV-1/PIPE-1 后的 /bin/shell；仍低于 PATH_OFF）。
    /// store 协议内容硬编码 offset 0——文件内容上限 = 区大小。
    pub const STORE_IO_OFF: usize = 0;
    pub const STORE_IO_SIZE: usize = 0xC_000;
    /// 客户端区块内路径字节 offset。
    pub const PATH_OFF: usize = 0x1_4000;
    /// 客户端区块内内容/ls 结果字节 offset。
    pub const DATA_OFF: usize = 0x1_8000;
    /// 单文件内容上限（= store 数据面区大小；超出 → ENAMETOOLONG）。
    pub const FS_CONTENT_MAX: usize = STORE_IO_SIZE - 512;
    /// vfs 根内对客户端区块的瞬时映射 VA（vfs 根内空闲段）。
    pub const SCRATCH_VA: usize = 0x5000_0000;
    /// pm → vfs 的 go 魔数（payload[0..4]）。
    pub const GO_MAGIC: u32 = 0x4D00_0001;
    /// 服务自注册的进程 provider 名（"vfs " 的 u32 LE；D42 统一键空间）。
    pub const NAME_VFS: u32 = 0x2073_6676;
    // ---- 命令（payload[0]）----
    /// 目录列举（路径 → DATA 区 newline 分隔的名字行；kind 后缀 `/`）。
    pub const CMD_LS: u8 = 1;
    /// 条目元数据（→ 值 0 = kind、值 1 = 文件字节数；目录 = 0）。
    /// FS-4：值 1 = 字节数。CLOCK-1：回复 payload[24..32] = mtime u64 LE
    ///（rdtime ticks；0 = 未知）。CLOCK-2：lorefs 树 reserved=1 带 mtime；
    /// tmpfs 写/mkdir 填。
    pub const CMD_STAT: u8 = 2;

    /// STAT 回复 `payload[24..32]` = mtime（rdtime ticks；短载荷 / 旧客户端 = 0）。
    pub fn stat_mtime(payload: &[u8]) -> u64 {
        if payload.len() < 32 {
            return 0;
        }
        let mut b = [0u8; 8];
        b.copy_from_slice(&payload[24..32]);
        u64::from_le_bytes(b)
    }
    /// 读文件（内容 → 客户端 DATA 区；→ 值 0 = **本次返回字节数**）。
    /// FS_READ 拦截。编号 3 固化（Task FS-2 不改编号、不新命令）。
    ///
    /// 请求载荷（相对 Message.payload）：
    /// `[0]=3`、`[4..12]=客户端区块 HPA`、`[12..16]=path_off`、
    /// `[16..20]=path_len`、`[20..24]=data_off`、`[24..28]=data_len`
    /// （= 请求长度 L；0 = 读到 EOF）、`[28..32]=offset` u32 LE
    /// （旧客户端 `Message::new` 清零 = 0）。
    ///
    /// 兼容语义：
    /// - `offset=0 && len=0` → 整文件（**旧行为**；值 0 = 返回字节数）
    /// - `offset=N && len=0` → 从 N 到 EOF（`file_len.saturating_sub(N)`，
    ///   上限 [`FS_CONTENT_MAX`]）
    /// - `offset=N && len=L>0` → `min(L, remaining, FS_CONTENT_MAX)`
    /// - `offset > file_len` → Success + 0 字节（POSIX pread past EOF）
    /// - 目录 → EISDIR；ENOENT 等旧错误码不变
    /// - `len=0` 不得被 `data_len > FS_CONTENT_MAX` 守卫误杀；
    ///   `len>0 && len>FS_CONTENT_MAX` → InvalidArg
    ///
    /// WRITE 载荷 `[28..32]` 见 [`CMD_WRITE`]（Task FS-3）。切片 = [`read_slice`]。
    pub const CMD_READ: u8 = 3;
    /// 写文件（DATA 区内容 + 长度）。FS_WRITE 拦截。
    ///
    /// 请求载荷同 READ；`[28..32]=offset` u32 LE（旧客户端清零 = 0）。
    ///
    /// - `offset=0` → **整文件覆盖**（旧行为；`data_len=0` = 空文件 / touch）
    /// - `offset=`[`WRITE_APPEND`]（`0xFFFF_FFFF`）→ 追加
    /// - `offset=N` → 从 N 起覆盖；`N > file_len` 零填空洞后写入
    /// - 结果长度 > [`FS_CONTENT_MAX`] → InvalidArg
    /// - 目录 → EISDIR；ENOENT 当 offset≠0 视为空文件再写（创建）
    ///
    /// 值 0 = 本次写入字节数。实现 = [`write_apply`]（lorefs/tmpfs 共用）。
    pub const CMD_WRITE: u8 = 4;
    /// CMD_WRITE 追加哨兵（payload[28..32]）。
    pub const WRITE_APPEND: u32 = 0xFFFF_FFFF;
    /// 建目录。FS_WRITE 拦截。
    pub const CMD_MKDIR: u8 = 5;
    /// 删文件（目录 → EISDIR）。FS_WRITE 拦截。
    pub const CMD_RM: u8 = 6;
    /// 快照（lorefs 根 = 分支 create + switch；与既有 snapshot 同源）。
    /// FS_WRITE 拦截。
    pub const CMD_SNAPSHOT: u8 = 7;
    /// 回滚（lorefs 根 = 分支 switch + 整树恢复）。FS_WRITE 拦截。
    pub const CMD_ROLLBACK: u8 = 8;
    /// 挂载表查询（无 cap 要求——公共元数据）。
    pub const CMD_MOUNTS: u8 = 9;
    /// shutdown（pm → vfs）：走 pm 退出协议（批准等待期间继续服务 1-9）。
    pub const CMD_SHUTDOWN: u8 = 10;
    // ---- 错误码 ----
    pub const ERR_SUCCESS: u32 = 0;
    pub const ERR_NOENT: u32 = 1;
    pub const ERR_ISDIR: u32 = 2;
    pub const ERR_NOTDIR: u32 = 3;
    pub const ERR_EXISTS: u32 = 4;
    pub const ERR_NOSPC: u32 = 5;
    pub const ERR_BADPATH: u32 = 6;
    /// pm cap_query → CapDenied（D40③ 同款访问点拦截，结构化）。
    pub const ERR_CAP_DENIED: u32 = 7;
    pub const ERR_INVALID_ARG: u32 = 8;
    /// 下层 store 错误（值 1 携带 store 错误码）。
    pub const ERR_STORE: u32 = 9;
    pub const ERR_NAMETOOLONG: u32 = 10;
    /// 只读挂载（FS-FAT `/disk`）。客户端打印名 `EROFS`。
    pub const ERR_ROFS: u32 = 11;
    // ---- 挂载表（静态，D51；动态 mount/unmount = Deferred）----
    /// `/`：lorefs 后端（lore 仓库当前分支 tip）。
    pub const MOUNT_ROOT: &str = "lorefs";
    /// `/tmp`：tmpfs 后端（内存 inode 树；不参与快照——内存语义）。
    pub const MOUNT_TMP: &str = "tmpfs";
    /// `/disk`：FAT32（virtio-blk disk_id=1；FS-FAT-W 可写）。
    pub const MOUNT_DISK: &str = "fatfs";

    /// CMD_READ 切片（Task FS-2）：从整对象内容切出本次返回区间。
    ///
    /// - `len == 0` → 从 `offset` 读到 EOF（上限 [`FS_CONTENT_MAX`]）
    /// - `len > 0` → `min(len, remaining, FS_CONTENT_MAX)`
    /// - `offset >= content.len()` → 空切片（POSIX pread past EOF）
    ///
    /// 整文件路径（`offset=0 && len=0`）若内容 > [`FS_CONTENT_MAX`]，
    /// 服务层仍报 ENAMETOOLONG（旧行为）；本 helper 只做切片，不报错。
    /// lorefs / tmpfs 必须走本函数，禁止复制两套。
    pub fn read_slice(content: &[u8], offset: u32, len: u32) -> &[u8] {
        let start = offset as usize;
        if start >= content.len() {
            return &[];
        }
        let remaining = content.len() - start;
        let want = if len == 0 {
            remaining
        } else {
            (len as usize).min(remaining)
        };
        let want = want.min(FS_CONTENT_MAX);
        &content[start..start + want]
    }

    /// CMD_WRITE 合成（Task FS-3）：把 `data` 落到 `existing` 上，写入 `out`。
    ///
    /// 返回新文件长度。`out` 须 ≥ [`FS_CONTENT_MAX`]。超上限 → `None`。
    /// lorefs / tmpfs 必须走本函数。
    pub fn write_apply(existing: &[u8], offset: u32, data: &[u8], out: &mut [u8]) -> Option<usize> {
        if data.len() > FS_CONTENT_MAX || out.len() < FS_CONTENT_MAX {
            return None;
        }
        if offset == 0 {
            out[..data.len()].copy_from_slice(data);
            return Some(data.len());
        }
        let start = if offset == WRITE_APPEND {
            existing.len()
        } else {
            offset as usize
        };
        let end = start.checked_add(data.len())?;
        if end > FS_CONTENT_MAX {
            return None;
        }
        let new_len = end.max(existing.len());
        if new_len > FS_CONTENT_MAX {
            return None;
        }
        out[..new_len].fill(0);
        let keep = existing.len().min(new_len);
        out[..keep].copy_from_slice(&existing[..keep]);
        out[start..end].copy_from_slice(data);
        Some(new_len)
    }
}

/// VU ecall 封装（编号/语义见 shared/ 契约；内核在 sepc+4 后恢复）。
/// 仅 riscv64 目标编译（含 ecall 内联汇编；host 测试构建不引用本模块）。
///
/// **FS-1 契约修正（2026-08-16，coder 实测根因）**：全部 asm! 声明
/// `out("t1") _`（clobber 声明——asm! 语法以虚拟输出寄存器表达）——内核 trap 入口（sos-kernel entry.S）在保存进程 t1
/// **之前**先用 t1 判断 trap 来源（csrr t1, sepc）→ 进程 t1 被覆盖为 0
/// 并随上下文恢复（既存内核缺陷，Task C 时期；历史从未暴露 = 寄存器
/// 分配碰巧）。本模块旧 asm! 未声明 clobber → LLVM 合法地把常量地址
/// 放进 t1 跨 ecall 复用；service-shell 的新文件命令代码布局变化后暴露：
/// ecall 后以 t1=0 读地址 0x28 → fatal scause=13（实测 stval=0x28）。
/// clobber 声明使 LLVM 在每次 ecall 后重载 t1——**语义零变化**（syscall
/// 编号/参数/错误码不动），全部 bin 重编译，代码生成与内核实际行为对齐。
/// 注：内核 entry.S 的保存顺序修复属 sos-kernel（Task C owned）范围，
/// 本任务不改（规格 Reject ①）——服务侧以契约声明修正覆盖。
#[cfg(target_arch = "riscv64")]
pub mod syscall {
    use core::arch::asm;
    // 债务门按“命中行”追踪旧 ABI；在 C7 整体删除前保持这个冻结集合为单行。
    #[rustfmt::skip]
    use shared::{Error, Message, SYSCALL_GETCHAR, SYSCALL_IPC_RECV, SYSCALL_IPC_SEND, SYSCALL_PROCESS_CREATE, SYSCALL_PROCESS_EXIT, SYSCALL_PRINT, SYSCALL_TIME, SYSCALL_WATCH, SYSCALL_WORKSPACE, SYSCALL_YIELD};

    /// 从内核返回的 usize 重建 Error（Error 为 repr(u32)，内核写入 a0 即其值；
    /// 未知值只可能是 ABI 漂移或内核 bug——与本库同仓同发，按本仓对不变量
    /// 破坏的既定失败模式直接 PANIC，不伪装成业务错误）。
    fn err_of(v: usize) -> Error {
        match v {
            0 => Error::Success,
            1 => Error::InvalidPid,
            2 => Error::QueueFull,
            3 => Error::NoFreeSlot,
            4 => Error::InvalidArg,
            5 => Error::NotFound,
            6 => Error::CapDenied,
            7 => Error::CapExpired,
            8 => Error::NoData,
            9 => Error::NoSpace,
            _ => panic!("unknown kernel error code from ecall: {v}"),
        }
    }

    /// 打印一个字符（SYSCALL_PRINT）。
    #[inline]
    pub fn putchar(c: u8) {
        unsafe {
            asm!(
                "ecall",
                in("a7") SYSCALL_PRINT,
                in("a0") c as usize,
                options(nostack, preserves_flags), out("t1") _
            );
        }
    }

    /// 主动让出 CPU（SYSCALL_YIELD，轮转主驱动是内核定时器）。
    #[inline]
    pub fn yield_now() {
        unsafe {
            asm!(
                "ecall",
                in("a7") SYSCALL_YIELD,
                options(nostack, preserves_flags), out("t1") _
            );
        }
    }

    /// IPC 发送（SYSCALL_IPC_SEND）：a0=接收方 pid、a1=消息指针。
    /// 返回结构化 Error（InvalidPid/QueueFull/Success）。
    #[inline]
    pub fn ipc_send(recver: usize, msg: *const Message) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") recver => err,
                in("a1") msg,
                in("a7") SYSCALL_IPC_SEND,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// IPC 接收（SYSCALL_IPC_RECV）：a0=消息指针。空队列 → 进程 Blocked
    /// （调度器跳过），消息投递时唤醒并回填，a0=Success。
    #[inline]
    pub fn ipc_recv(msg: *mut Message) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") msg => err,
                in("a7") SYSCALL_IPC_RECV,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// 创建进程（SYSCALL_PROCESS_CREATE）：a0=镜像 HPA、a1=大小、a2=目标 VA。
    /// 成功 (Error::Success, 新 pid)；失败 (具体错误码, 0)。
    #[inline]
    pub fn process_create(hpa: usize, size: usize, va: usize) -> (Error, usize) {
        let (err, pid): (usize, usize);
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") hpa => err,
                inlateout("a1") size => pid,
                in("a2") va,
                in("a7") SYSCALL_PROCESS_CREATE,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        (err_of(err), pid)
    }

    /// 区块映射（SYSCALL_MAP_BLOCK）：a0=pid、a1=VA、a2=GPA、a3=perm。
    #[inline]
    pub fn map_block(pid: usize, va: usize, gpa: usize, perm: usize) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") pid => err,
                in("a1") va,
                in("a2") gpa,
                in("a3") perm,
                in("a7") shared::SYSCALL_MAP_BLOCK,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// 区块解除映射（SYSCALL_UNMAP_BLOCK）：a0=pid、a1=VA。
    #[inline]
    pub fn unmap_block(pid: usize, va: usize) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") pid => err,
                in("a1") va,
                in("a7") shared::SYSCALL_UNMAP_BLOCK,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// 退出当前进程（SYSCALL_PROCESS_EXIT）：槽释放、独立根销毁、队列槽
    /// 归还内核池。不返回。
    #[inline]
    pub fn process_exit() -> ! {
        unsafe {
            asm!(
                "ecall",
                in("a7") SYSCALL_PROCESS_EXIT,
                options(noreturn)
            );
        }
    }

    /// 死亡观察注册/清除（SYSCALL_WATCH，F1b D43 + 用户裁决 2026-08-14）：
    /// a0 = 被观察 pid、a1 = op（WATCH_OP_REGISTER 注册 / WATCH_OP_CLEAR
    /// 清除），watcher = 调用者自身。清除仅在现有 watcher == 调用者时生效
    /// （第三方 → InvalidArg；无 watcher → 幂等 Success）。返回结构化 Error
    /// （Success / InvalidPid = pid 不存在或已退出 / InvalidArg = op 非法
    /// 或第三方 watcher 清除）。被观察进程死亡转换时内核向本进程投递死亡
    /// 记录（sender = 死亡 pid、payload = MAGIC_DEATH + DeathCause，见
    /// shared/ 契约）。
    #[inline]
    pub fn watch(pid: usize, op: usize) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") pid => err,
                in("a1") op,
                in("a7") SYSCALL_WATCH,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        err_of(err)
    }

    /// 读 mtime（SYSCALL_TIME，Task G D45 时限语义的时钟源）：内核转发
    /// rdtime，返回完整 u64（a0=低 32 位、a1=高 32 位，见 shared/ 契约）。
    /// VU 进程不可直接执行 rdtime（VS 的 scounteren 未使能 TM → 非法指令
    /// 死亡转换），cap 时限检查一律经本封装。
    #[inline]
    pub fn time() -> u64 {
        let lo: usize;
        let hi: usize;
        unsafe {
            asm!(
                "ecall",
                in("a7") SYSCALL_TIME,
                lateout("a0") lo,
                lateout("a1") hi,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        (lo as u64 & 0xFFFF_FFFF) | ((hi as u64) << 32)
    }

    /// 控制台输入（SYSCALL_GETCHAR，Task J D47 非阻塞语义）：内核经 VS
    /// ecall a7=2 转发 HS→M rustsbi（固件补丁非阻塞——有数据返回字符、
    /// 无数据返回 -1），内核把 -1 映射为 NoData、字符映射为
    /// (Success, a1=字符)。返回 (Error, 字符)；字符仅在 Success 时有效。
    /// 内核不缓存：轮询节奏（NoData → yield）由调用方（shell 读行循环）负责。
    #[inline]
    pub fn getchar() -> (Error, u8) {
        let err: usize;
        let ch: usize;
        unsafe {
            asm!(
                "ecall",
                in("a7") SYSCALL_GETCHAR,
                lateout("a0") err,
                lateout("a1") ch,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        (err_of(err), ch as u8)
    }

    /// workspace 操作组（SYSCALL_WORKSPACE，Task W1）：a0=op（WS_OP_*）、
    /// a1=id、a2=reserved（必须 0）。内核校验 op/a2 并经 VS ecall
    /// a7=0x57533132 转发 HS（hivebase guest 表，D28——内核不承载
    /// workspace 语义）。返回 (Error, data)——data 字段表按 op 见
    /// shared/ SYSCALL_WORKSPACE 契约（list = count|位图；status =
    /// 状态|region_start；create/destroy/restart = ws id）。
    #[inline]
    pub fn workspace(op: usize, id: usize, reserved: usize) -> (Error, usize) {
        let err: usize;
        let data: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") op => err,
                inlateout("a1") id => data,
                in("a2") reserved,
                in("a7") SYSCALL_WORKSPACE,
                options(nostack, preserves_flags), out("t1") _
            );
        }
        (err_of(err), data)
    }
}

/// 经 print syscall 的输出。仅 riscv64 目标编译（依赖 [`syscall`]）。
#[cfg(target_arch = "riscv64")]
pub mod console {
    use crate::syscall::putchar;

    pub fn putstr(s: &str) {
        for c in s.bytes() {
            putchar(c);
        }
    }

    pub fn putdec(mut n: usize) {
        if n == 0 {
            putchar(b'0');
            return;
        }
        let mut buf = [0u8; 20];
        let mut i = buf.len();
        while n > 0 {
            i -= 1;
            buf[i] = b'0' + (n % 10) as u8;
            n /= 10;
        }
        for b in &buf[i..] {
            putchar(*b);
        }
    }

    pub fn puthex(v: usize) {
        putstr("0x");
        for shift in (0..usize::BITS).step_by(4).rev() {
            let nibble = ((v >> shift) & 0xf) as u8;
            putchar(if nibble < 10 {
                b'0' + nibble
            } else {
                b'a' + nibble - 10
            });
        }
    }

    /// 2 位十六进制（0xNN；W1 证据行：8 位位图等小值——紧凑锚点，
    /// 与 puthex 的 16 位全宽区分；高位置零截断）。
    pub fn puthex8(v: usize) {
        putstr("0x");
        for shift in (0..8).step_by(4).rev() {
            let nibble = ((v >> shift) & 0xf) as u8;
            putchar(if nibble < 10 {
                b'0' + nibble
            } else {
                b'a' + nibble - 10
            });
        }
    }

    /// 8 位十六进制（0xNNNNNNNN；W1 证据行：region HPA 类 32 位值——紧凑
    /// 锚点；高位超 32 位截断）。
    pub fn puthex32(v: usize) {
        putstr("0x");
        for shift in (0..32).step_by(4).rev() {
            let nibble = ((v >> shift) & 0xf) as u8;
            putchar(if nibble < 10 {
                b'0' + nibble
            } else {
                b'a' + nibble - 10
            });
        }
    }

    /// 任意字节串的小写十六进制输出（E2b：32 字节 revision 地址的证据打印）。
    pub fn puthex_bytes(bytes: &[u8]) {
        for b in bytes {
            let hi = b >> 4;
            let lo = b & 0xf;
            putchar(if hi < 10 { b'0' + hi } else { b'a' + hi - 10 });
            putchar(if lo < 10 { b'0' + lo } else { b'a' + lo - 10 });
        }
    }
}

/// Legacy store/vfs 的固定容量 bootstrap allocator backend。
///
/// H2 使用 `mem` 的 page-local core：按 allocator 页对齐 arena、独立控制存储，
/// `layout.align() > 16` 或容量耗尽返回 null。这里只提供串行 bootstrap
/// 身份和固定 seed，不代表正式 Native Thread identity、熵或 D122 MM backing。
/// 正式 Package consumer 仍须通过原 MM reserve/commit/decommit/release 门。
pub mod bump {
    use core::alloc::{GlobalAlloc, Layout};
    use core::cell::UnsafeCell;
    use core::ptr::{self, NonNull};

    use mem::{Heap, Owner, Page, PAGE};

    /// 可用 payload arena 容量：原 1MiB + 128KiB，另有对齐余量和独立 metadata。
    pub const HEAP_SIZE: usize = 0x12_0000; // 1 MiB + 128 KiB

    // Derive the aligned window explicitly: some host linkers cap BSS alignment.
    #[repr(align(16))]
    struct Arena([u8; HEAP_SIZE + PAGE - 1]);

    struct ArenaCell(UnsafeCell<Arena>);
    /// SAFETY：非 pub、单 hart 顺序执行（VU 进程无并发路径）。
    unsafe impl Sync for ArenaCell {}

    struct HeapCell(UnsafeCell<Option<Heap<'static>>>);
    /// SAFETY：同 ArenaCell。
    unsafe impl Sync for HeapCell {}

    // Independent bootstrap control storage; never allocated from ARENA.
    const HEAP_PAGES: usize = HEAP_SIZE / PAGE;
    struct ControlCell(UnsafeCell<[Page; HEAP_PAGES]>);
    /// SAFETY: this legacy bootstrap backend has one serial owner.
    unsafe impl Sync for ControlCell {}
    static CONTROL: ControlCell = ControlCell(UnsafeCell::new([const { Page::EMPTY }; HEAP_PAGES]));

    static ARENA: ArenaCell = ArenaCell(UnsafeCell::new(Arena([0; HEAP_SIZE + PAGE - 1])));
    static HEAP: HeapCell = HeapCell(UnsafeCell::new(None));

    fn heap() -> Option<&'static mut Heap<'static>> {
        // SAFETY：单 hart；本函数是 alloc/dealloc 的唯一入口。
        unsafe {
            let slot = &mut *HEAP.0.get();
            if slot.is_none() {
                let storage = (*ARENA.0.get()).0.as_mut_ptr();
                let padding = (PAGE - storage as usize % PAGE) % PAGE;
                let base = storage.add(padding);
                // Local bootstrap identities, not kernel Thread/capability facts.
                *slot = Heap::new(
                    base,
                    HEAP_SIZE,
                    &mut *CONTROL.0.get(),
                    Owner {
                        thread: 1,
                        epoch: 1,
                    },
                    1,
                )
                .ok();
            }
            slot.as_mut()
        }
    }

    /// 堆分配器实例（bin 内以 `#[global_allocator]` 声明）。
    /// 类型名保留 `BumpAllocator`：两处声明面零改动。
    pub struct BumpAllocator {
        _priv: (),
    }
    /// SAFETY：非 pub、单 hart 顺序执行。
    unsafe impl Sync for BumpAllocator {}

    impl BumpAllocator {
        pub const fn new() -> Self {
            BumpAllocator { _priv: () }
        }
    }

    unsafe impl GlobalAlloc for BumpAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            if layout.size() == 0 {
                return layout.align() as *mut u8;
            }
            if layout.align() > 16 {
                return ptr::null_mut();
            }
            heap()
                .and_then(|h| h.alloc(layout.size()).ok())
                .map(|p| p.as_ptr())
                .unwrap_or(ptr::null_mut())
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            if layout.size() == 0 {
                return;
            }
            if let Some(p) = NonNull::new(ptr) {
                if let Some(heap) = heap() {
                    let _ = heap.dealloc(p);
                }
            }
        }
    }

    #[cfg(test)]
    pub fn reset_for_test() {
        unsafe {
            *HEAP.0.get() = None;
            (*ARENA.0.get()).0.fill(0);
        }
    }
}

/// Task M2/M5/BIN-LORE：/bin 命令表一致性（tag/名字唯一；无槽 VA）。
#[cfg(test)]
mod bin_table_tests {
    use super::bin_protocol::{
        tag_from_name, BIN_APPS, IMAGE_CAP, TAG_CUT, TAG_DD, TAG_LORE, TAG_MV, TAG_NETSTAT,
        TAG_SORT, TAG_TR, TAG_UNIQ, TAG_WC,
    };
    use super::vfs_protocol::FS_CONTENT_MAX;

    #[test]
    fn bin_table_has_24_unique_entries() {
        assert_eq!(BIN_APPS.len(), 35);
        assert_eq!(BIN_APPS[14].name, "wc");
        assert_eq!(BIN_APPS[14].tag, TAG_WC);
        assert_eq!(BIN_APPS[23].name, "mv");
        assert_eq!(BIN_APPS[23].tag, TAG_MV);
        assert_eq!(BIN_APPS[24].name, "head");
        assert_eq!(BIN_APPS[25].name, "tail");
        assert_eq!(BIN_APPS[26].name, "grep");
        assert_eq!(BIN_APPS[27].name, "test");
        assert_eq!(BIN_APPS[28].name, "lore");
        assert_eq!(BIN_APPS[28].tag, TAG_LORE);
        assert_eq!(BIN_APPS[29].name, "netstat");
        assert_eq!(BIN_APPS[29].tag, TAG_NETSTAT);
        assert_eq!(BIN_APPS[30].name, "sort");
        assert_eq!(BIN_APPS[30].tag, TAG_SORT);
        assert_eq!(BIN_APPS[31].name, "uniq");
        assert_eq!(BIN_APPS[31].tag, TAG_UNIQ);
        assert_eq!(BIN_APPS[32].name, "dd");
        assert_eq!(BIN_APPS[32].tag, TAG_DD);
        assert_eq!(BIN_APPS[33].name, "tr");
        assert_eq!(BIN_APPS[33].tag, TAG_TR);
        assert_eq!(BIN_APPS[34].name, "cut");
        assert_eq!(BIN_APPS[34].tag, TAG_CUT);
        for (i, a) in BIN_APPS.iter().enumerate() {
            assert_eq!(
                a.tag,
                tag_from_name(a.name),
                "{}: tag ≠ tag_from_name",
                a.name
            );
            for (j, b) in BIN_APPS.iter().enumerate() {
                if i != j {
                    assert_ne!(a.tag, b.tag, "tag collision at {} vs {}", a.name, b.name);
                    assert_ne!(a.name, b.name, "name dup");
                }
            }
        }
    }

    #[test]
    fn bin_image_cap_is_fs_content_max() {
        assert_eq!(IMAGE_CAP, FS_CONTENT_MAX);
    }
}

/// Task FS-2：CMD_READ `read_slice` host 单测（真实 helper 路径）。
#[cfg(test)]
mod vfs_read_slice_tests {
    use super::vfs_protocol::{read_slice, FS_CONTENT_MAX};

    #[test]
    fn read_slice_whole_file_offset0_len0() {
        let c = b"hello world";
        assert_eq!(read_slice(c, 0, 0), b"hello world");
        assert_eq!(read_slice(b"", 0, 0), b"");
    }

    #[test]
    fn read_slice_mid_offset() {
        let c = b"hello world";
        assert_eq!(read_slice(c, 6, 5), b"world");
        assert_eq!(read_slice(c, 6, 0), b"world");
        assert_eq!(read_slice(c, 1, 3), b"ell");
    }

    #[test]
    fn read_slice_offset_eq_len_is_empty() {
        let c = b"hello";
        assert_eq!(read_slice(c, 5, 0), b"");
        assert_eq!(read_slice(c, 5, 10), b"");
    }

    #[test]
    fn read_slice_past_eof_is_empty() {
        let c = b"hello";
        assert_eq!(read_slice(c, 6, 0), b"");
        assert_eq!(read_slice(c, 100, 4), b"");
        assert_eq!(read_slice(b"", 1, 0), b"");
    }

    #[test]
    fn read_slice_len_truncates() {
        let c = b"hello world";
        assert_eq!(read_slice(c, 0, 5), b"hello");
        assert_eq!(read_slice(c, 7, 100), b"orld");
    }

    #[test]
    fn read_slice_caps_at_fs_content_max() {
        let big = [b'x'; FS_CONTENT_MAX + 10];
        assert_eq!(read_slice(&big, 0, 0).len(), FS_CONTENT_MAX);
        assert_eq!(
            read_slice(&big, 0, (FS_CONTENT_MAX as u32) + 1).len(),
            FS_CONTENT_MAX
        );
        assert_eq!(read_slice(&big, 10, 0).len(), FS_CONTENT_MAX);
    }
}

/// Task FS-3：CMD_WRITE `write_apply` host 单测。
#[cfg(test)]
mod vfs_write_apply_tests {
    use super::vfs_protocol::{write_apply, FS_CONTENT_MAX, WRITE_APPEND};

    fn apply<'a>(existing: &[u8], offset: u32, data: &[u8], buf: &'a mut [u8]) -> Option<&'a [u8]> {
        write_apply(existing, offset, data, buf).map(|n| &buf[..n])
    }

    #[test]
    fn overwrite_offset0_replaces() {
        let mut buf = [0u8; FS_CONTENT_MAX];
        assert_eq!(apply(b"hello", 0, b"xy", &mut buf), Some(b"xy".as_ref()));
        assert_eq!(apply(b"hello", 0, b"", &mut buf), Some(b"".as_ref()));
        assert_eq!(apply(b"", 0, b"ab", &mut buf), Some(b"ab".as_ref()));
    }

    #[test]
    fn append_extends() {
        let mut buf = [0u8; FS_CONTENT_MAX];
        assert_eq!(
            apply(b"hello", WRITE_APPEND, b" world", &mut buf),
            Some(b"hello world".as_ref())
        );
        assert_eq!(
            apply(b"", WRITE_APPEND, b"ab", &mut buf),
            Some(b"ab".as_ref())
        );
    }

    #[test]
    fn mid_offset_overwrites_and_grows() {
        let mut buf = [0u8; FS_CONTENT_MAX];
        assert_eq!(apply(b"hello", 1, b"i", &mut buf), Some(b"hillo".as_ref()));
        assert_eq!(apply(b"ab", 2, b"cd", &mut buf), Some(b"abcd".as_ref()));
    }

    #[test]
    fn past_eof_zero_fills() {
        let mut buf = [0u8; FS_CONTENT_MAX];
        assert_eq!(apply(b"ab", 4, b"z", &mut buf), Some(b"ab\0\0z".as_ref()));
    }

    #[test]
    fn over_cap_is_none() {
        let mut buf = [0u8; FS_CONTENT_MAX];
        let data = [b'x'; FS_CONTENT_MAX + 1];
        assert!(apply(b"", 0, &data, &mut buf).is_none());
        let almost = [b'y'; 8];
        let exist = [b'z'; FS_CONTENT_MAX - 4];
        assert!(apply(&exist, WRITE_APPEND, &almost, &mut buf).is_none());
    }
}

/// Task CLOCK-1：STAT `stat_mtime` host 单测。
#[cfg(test)]
mod vfs_stat_mtime_tests {
    use super::vfs_protocol::stat_mtime;

    #[test]
    fn short_payload_is_zero() {
        assert_eq!(stat_mtime(&[]), 0);
        assert_eq!(stat_mtime(&[0; 24]), 0);
    }

    #[test]
    fn reads_le_u64_at_24() {
        let mut p = [0u8; 32];
        p[24..32].copy_from_slice(&0x0102_0304_0506_0708u64.to_le_bytes());
        assert_eq!(stat_mtime(&p), 0x0102_0304_0506_0708);
    }
}

// ---------------------------------------------------------------------------
// Task N2/N3（2026-08-16）：demo 编排协议常量（shell 内建 demo 命令与 pm
// 的协作面）。只追加新命令编号 11，1-10 语义不变。
//
// - CMD_NET_DEMO：demo net 需要 pm 执行 net 按需创建/退出（进程生命周期
//   owner = pm——filler 纪律/区块分配/watch/cap 快照全在 pm；FS-1 裁决
//   ①「NORMAL 不常驻 net」的按需触发路径）。shell 前台等待回复。
// - BANNER：NORMAL boot banner（shell 在 GO 后打印；**仅 NORMAL**——
//   VERIFY 的 shell 行为逐字不变）。
// - DEMO_FS_REGRANT_TICKS：demo caps 重授权时限（shell → pm
//   CMD_CAP_GRANT 的 deadline 时长，与 pm 侧 FS_GRANT_SLICES_LONG(2000)
//   × G_TIME_SLICE_TICKS(500_000) 同值互指——normal_boot 的 shell 长
//   授权同款）。
// ---------------------------------------------------------------------------
pub mod demo_protocol {
    /// pm 命令：net demo（shell → pm；payload[0]=CMD_NET_DEMO）。pm 执行
    /// net 按需创建（3 filler 占 5/7/9 → net 落 slot 12 + 三块映射 +
    /// simulated 渠道一轮）→ CMD_SHUTDOWN 退出协议 → 区块归还，回复
    /// [0]=11、[4..8]=err、[8..16]=rx_bytes u64 LE、[16..24]=
    /// throughput_bps u64 LE（CMD_METRICS 实测值——禁止硬编码）。
    pub const CMD_NET_DEMO: u8 = 11;
    /// NORMAL boot banner（一行；shell GO 后打印）。run.sh NORMAL 判定
    /// 锚点与本节互指。**纯 ASCII**（非 ASCII 字节会被 QEMU 控制台二次
    /// 编码，judgment 约定）。
    pub const BANNER: &str = "[sos-services] service-shell: ScriptOS v0.1-alpha - NORMAL mode (interactive; services quiet) - features: fs+snapshot / caps / blk / ws / net-on-demand; try 'help' / 'about' / 'feat' / 'demo <feat>'";
    /// demo caps 的 FS_READ 重授权时限（rdtime ticks）。
    pub const DEMO_FS_REGRANT_TICKS: u64 = 1_000_000_000;
}

/// MEM-2/3：`BumpAllocator` 经 `mem::Heap` 回收。单测合成一条——
/// 堆是进程级 static，分测并行会互相 `reset`。
#[cfg(test)]
mod bump_recycle_tests {
    use super::bump::{reset_for_test, BumpAllocator, HEAP_SIZE};
    use core::alloc::{GlobalAlloc, Layout};

    #[test]
    fn size_class_recycles_aligns_and_is_one_mib() {
        assert_eq!(HEAP_SIZE, 0x12_0000);
        reset_for_test();
        let a = BumpAllocator::new();
        unsafe {
            let small = Layout::from_size_align(24, 1).unwrap();
            let p1 = a.alloc(small);
            assert!(!p1.is_null());
            assert_eq!(p1 as usize % 16, 0);
            a.dealloc(p1, small);
            let p2 = a.alloc(small);
            assert_eq!(p1, p2, "empty retained page must be reusable");
            a.dealloc(p2, small);

            let large = Layout::from_size_align(mem::PAGE + 1, 8).unwrap();
            let q1 = a.alloc(large);
            assert!(!q1.is_null());
            a.dealloc(q1, large);
            let q2 = a.alloc(large);
            assert_eq!(q1, q2, "released large range must be reusable");
            a.dealloc(q2, large);
        }
    }
}
