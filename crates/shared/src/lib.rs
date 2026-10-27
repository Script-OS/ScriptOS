//! `shared` —— 跨 crate 公共契约。
//!
//! [`kernel_abi`] 是 D110 定义的 ScriptOS Native kernel ABI v5.1 权威线级契约。
//! 本文件顶层保留的 `SYSCALL_*`、[`Message`] 与 [`Error`] 只服务尚未迁出的
//! 历史 POC；它们不是正式 ABI，也不再遵循“只可追加”的演进规则。P1 切换
//! 完成后必须整体删除，禁止为它们建立兼容 personality 或双 ABI 分发。
//!
//! 本 crate 只含语义不变量（const/enum/struct + 文档）和 authority-free canonical wire
//! decoder，**不含任何内核实现**（进程表、调度器、队列、真实性判断与状态发布均为
//! 对应 authority 内部实现，不得进入本 crate）。
//!
//! 测试进程（p1.S/p2.S）为 PIC 汇编，按本文件硬编码编号与 Message 布局
//! （offset 互指，见 `Message` 注释）；未来 Rust 用户进程直接依赖本 crate。

#![no_std]

pub mod assembly_data_grant;
#[cfg(feature = "raw-store-format")]
pub mod audit_checkpoint;
pub mod audit_record;
pub mod block_service;
pub mod blueprint_selection;
pub mod boot_bundle;
pub mod boot_control;
pub mod boot_kernel;
#[cfg(feature = "boot-handoff")]
pub mod boot_memory_import;
pub mod boot_native_source;
pub mod boot_policy;
pub mod boot_private_handoff;
pub mod boot_resident_gateway;
pub mod boot_root;
pub mod boot_slot;
pub mod bootstrap_catalog;
pub mod bootstrap_preparation;
pub mod build_provenance;
pub mod byte_stream;
pub mod terminal_service;
pub mod shell_entry;
pub mod file_actions;
pub mod uart_driver;
pub mod content_abi_contract;
pub mod completion_record;
pub mod credential_enrollment;
pub mod credential_record;
pub mod credential_service;
pub mod dependency_forest;
pub mod device_gateway;
pub mod entropy_source;
pub mod entry_contract;
pub mod environment_policy;
pub mod fault_ipc;
pub mod identity_creation;
pub mod identity_membership;
pub mod identity_service;
pub mod identity_admission;
pub mod identity_user_record;
pub mod interface_contract;
pub mod interface_policy;
pub mod invocation_policy;
pub mod kernel_abi;
pub mod local_workspace_channel;
#[cfg(feature = "boot-handoff")]
pub mod m1_boot_control;
#[cfg(feature = "boot-handoff")]
pub mod m1_boot_slot;
#[cfg(feature = "boot-handoff")]
pub mod m1_boot_source;
#[cfg(feature = "machine-generation")]
pub mod machine_generation;
#[cfg(feature = "c4-memory-import")]
pub mod memory_control_anonymous;
#[cfg(feature = "c4-memory-import")]
pub mod memory_control_source;
#[cfg(feature = "c4-memory-import")]
pub mod memory_control_ordinary;
pub mod memory_security;
pub mod memory_service;
pub mod native_action;
pub mod native_assembly;
pub mod native_assembly_operation;
pub mod resource_policy;
pub mod sealed_object;
pub mod service_blueprint;
pub mod workspace_memory_gateway;
pub mod workspace_policy;
pub use memory_security::MemorySecurityClass;
pub mod native_notes;
pub mod native_profile;
pub mod namespace;
pub mod ordinary_endpoint;
pub mod caller_source;
pub mod raw_store_caller_bindings;
pub mod service_bindings;
pub mod package_catalog_service;
pub mod package_manifest;
pub mod package_object_storage;
pub mod package_publication;
pub mod package_record;
pub mod package_requirements;
pub mod package_service_requirements;
pub mod process_service;
#[cfg(feature = "platform-resource")]
pub mod platform_resource;
pub mod random_service;
pub mod raw_store;
pub mod raw_store_service;
pub mod vfs_revision;
pub mod startup_abi;
pub mod state_schema;
pub mod system_boot;
pub mod wire;

/// 历史 POC syscall 编号表；只允许迁移期调用方使用。
pub const SYSCALL_PRINT: u32 = 1;
/// 主动让出 CPU（C1 起存在；C2 保持编号不变）。
pub const SYSCALL_YIELD: u32 = 2;
/// IPC 发送：a0 = 接收方 pid，a1 = 消息指针（`*Message`，用户地址）。
/// 返回 a0 = `Error`（Success/InvalidPid/QueueFull）。
pub const SYSCALL_IPC_SEND: u32 = 3;
/// IPC 接收：a0 = 消息指针（内核写入接收到的消息）。
/// 空队列 → 进程 Blocked（不参与调度），消息投递时唤醒并回填；
/// 唤醒后 a0 = Success。返回 a0 = `Error`。
pub const SYSCALL_IPC_RECV: u32 = 4;

// ---------------------------------------------------------------------------
// Task D1 追加（编号 5+；1-4 编号/语义/布局不可变，见 D31）。
// 服务侧调用方：sos-services 的 service-pm（Rust，直接依赖本 crate）；
// 汇编客户端 P1 按下方 ABI 硬编码请求/回复布局（见 sos-kernel/src/p1.S）。
// ---------------------------------------------------------------------------

/// 创建进程（进程管理服务调用的内核原语）：a0 = 镜像 GPA 源（2MiB 对齐、
/// 位于本 workspace 窗口内；恒等窗口下数值 = 旧「HPA」常量）、
/// a1 = 镜像大小（>0 且 ≤2MiB 区块）、
/// a2 = 目标 VA（2MiB 对齐、用户区 0x40000000..0x80000000）。
/// 内核构造**该进程独立的 Sv39 根页表**（内核区 U=0 共享、用户区 U=1 独立）
/// 并把目标 VA 映射到镜像 GPA（2MiB 区块粒度）。HPA 不进本 syscall。
/// 成功：a0 = `Error::Success`、a1 = 新 pid；失败：a0 = 具体错误码
/// （NoFreeSlot = 进程表无空闲槽；InvalidArg = VA/GPA/大小非法）。
pub const SYSCALL_PROCESS_CREATE: u32 = 5;

/// 区块映射原语：a0 = 进程 pid、a1 = VA（2MiB 对齐、用户区）、
/// a2 = 2MiB 区块 **GPA**（2MiB 对齐、本 workspace 窗口 / cache 区；
/// 恒等窗口下数值与旧 HPA 常量相同）、a3 = perm
/// （bit0=R、bit1=W、bit2=X，非 0 且 ≤7）。返回 a0 = `Error`。
/// 页表操作在内核（GVA↔GPA）；区块策略在 MM；HPA 在 HiveBase（D13/D65）。
pub const SYSCALL_MAP_BLOCK: u32 = 6;

/// 区块解除映射原语：a0 = 进程 pid、a1 = VA（2MiB 对齐、用户区）。
/// 清空该进程用户中间表的对应 leaf（幂等：未映射的 VA 同样返回 Success）。
/// 返回 a0 = `Error`（InvalidPid = 进程不存在；InvalidArg = VA 非法）。
pub const SYSCALL_UNMAP_BLOCK: u32 = 7;

/// 退出当前进程（无参数）：释放进程槽（独立 Sv39 根销毁、IPC 队列槽归还
/// 内核池），调度器不再选中。不返回（当前上下文被释放，内核切到下一进程）。
pub const SYSCALL_PROCESS_EXIT: u32 = 8;

// ---------------------------------------------------------------------------
// Task F1b 追加（编号 9；0–8 编号/语义/布局不可变，见 D31/D33/D43）。
// 调用方：sos-services 的 service-pm（Rust，直接依赖本 crate）。
// ---------------------------------------------------------------------------

/// 死亡观察注册/清除（F1b，D43 + 用户裁决 2026-08-14「批准时撤销 watch」）：
/// a0 = 被观察 pid、a1 = op（[`WATCH_OP_REGISTER`] 注册 / [`WATCH_OP_CLEAR`]
/// 清除）。注册时 watcher = **调用者自身**（每进程一个 watcher 槽，重复
/// watch 覆盖旧值）；清除时**仅当现有 watcher == 调用者时生效**，watcher
/// 为第三方 → InvalidArg 结构化拒绝（内核打印区分文案）；现有 watcher 为
/// 无 → 幂等 Success（无观察关系可撤销，pm 对非自身创建的进程批准退出时
/// 走此路径）。被观察进程发生死亡转换（exit
/// syscall 或 VU 致命 fault）时，内核向 watcher 投递死亡记录 Message
/// （sender = 死亡 pid、payload 见 [`MAGIC_DEATH`]/[`DeathCause`]）。
/// **协议退出无死亡记录**：pm 在批准 exit_request 前调清除 → 请求方随后
/// 内核 exit 的死亡转换不再投递；死亡记录只覆盖绕协议 exit 与 VU 致命
/// fault 两类非协议死亡。
/// 返回 a0 = `Error`（Success / InvalidPid = pid 不存在或已退出；
/// InvalidArg = op 非 0/1，或清除时现有 watcher 为第三方）。
pub const SYSCALL_WATCH: u32 = 9;

/// watch op：注册（watcher = 调用者自身；重复注册覆盖旧值）。
pub const WATCH_OP_REGISTER: u32 = 0;
/// watch op：清除（仅当现有 watcher == 调用者时生效；第三方 watcher →
/// InvalidArg；无 watcher → 幂等 Success）。
pub const WATCH_OP_CLEAR: u32 = 1;

// ---------------------------------------------------------------------------
// Task G 追加（编号 10；0–9 编号/语义/布局不可变，见 D31/D33/D45）。
// 调用方：sos-services 的 service-pm（Rust，直接依赖本 crate）。
// ---------------------------------------------------------------------------

/// 读 mtime（rdtime 转发，D45 时限语义的时钟源）：VU 进程不可直接执行
/// rdtime（VS 的 scounteren 未使能 TM → 非法指令死亡转换），经本 syscall
/// 转发。返回 u64：a0 = 低 32 位、a1 = 高 32 位（与 RISC-V mtime 全宽
/// 一致；QEMU virt CLINT = 10MHz → 100ns/tick）。
pub const SYSCALL_TIME: u32 = 10;

// ---------------------------------------------------------------------------
// Task J 追加（编号 11；0–10 编号/语义/布局不可变，见 D31/D33/D45）。
// 调用方：sos-services 的 service-shell（Rust，直接依赖本 crate）。
// ---------------------------------------------------------------------------

/// 控制台输入（D47，Task J）：非阻塞 getchar——VU 进程经本 syscall 请求
/// 一个输入字符，内核经 VS ecall a7=2（SBI legacy console_getchar）转发
/// HS → M 态 rustsbi（固件补丁提供非阻塞语义，见 crates/boot/build-fw.sh）。
/// 返回 a0 = `Error`（Success = 有字符、a1 = 字符值 0..=255；
/// NoData = 当前无输入）。**内核不缓存**：输入缓冲在 shell 层
/// （读行循环 = getchar 轮询 + yield）。
pub const SYSCALL_GETCHAR: u32 = 11;

// ---------------------------------------------------------------------------
// Task W1 追加（编号 12；0–11 编号/语义/布局不可变）。ABI 扩展经用户批准
// （2026-08-16，Task W 系列架构缺口①）；调用方 = sos-services 的 service-pm
// （VERIFY 场景）与 /bin/ws 命令 app（NORMAL）。
// ---------------------------------------------------------------------------

/// workspace 操作组（W1，2026-08-16；W2 追加 op 5/6；MEM-1 追加 op 7
/// grow）：a7=12、a0=op（[`WS_OP_LIST`]..[`WS_OP_SELF`] + [`WS_OP_GROW`]）、
/// a1=id（list/create/self 忽略；status/destroy/restart/switch/grow 为
/// 目标 ws id）、a2=reserved（op 0–6 **必须 0**；op 7 = 额外 2MiB 单位数，
/// **必须 ≥1**）。
///
/// **特权组件职责**：workspace 生命周期在 HiveBase（HS，D28——guest 表、
/// HPA 区域分配器、轮转集都在 HS）。内核只校验 op/a2 并经 VS ecall
/// a7=0x57533132 转发 HS，**不承载 workspace 语义、不实现 guest 表**
/// （转发透明——任何 guest 表/区域/轮转状态都由 HS 维护）。
///
/// **ws id 空间**（用户可见；与 guest 表句柄分离，HS 侧映射）：
/// 0 = kernel guest A（固定注册；**不可 destroy/restart → InvalidArg**）、
/// 1 = B2（F2 偏移映射探针 guest，固定注册）、2..7 = 动态 guest
/// （first-fit 分配/回收，上限 = guest 表容量 MAX_GUESTS=8）。
///
/// 返回字段表（a0=`Error`、a1=data；全部 op 失败时 data 无意义）：
/// - list：Success + a1 = count（位 0..8）| 在位位图（位 8..16；
///   bit i = ws id i 在位）。
/// - status：Success + a1 = 状态（位 0..8，[`WS_STATE_RUNNING`]=0 运行 /
///   [`WS_STATE_DEAD`]=1 已终止 / [`WS_STATE_DONE`]=2 已完成）|
///   region_start（位 8..；guest 区域 HPA 起点——/bin/ws 的 per-guest
///   region 证据行与地址复用证据的数据源）。
/// - create：Success + a1 = 新 ws id（2..7）；HS 从区域分配器取空闲 2MiB
///   区块 + 装载恒等映射探针镜像 + 注册进轮转集。
/// - destroy：Success + a1 = 0（真实回收：区域/页表/guest 槽/ws id 全部
///   释放可复用）。
/// - restart：Success + a1 = 新 ws id（目标在位时先 destroy，再走通用
///   create；目标不在位时直接 create）。调用者必须使用回复的 id 查询
///   status。ws id 与 HPA 均独立 first-fit；同 id/同 HPA 只是在固定
///   NORMAL fixture 中观察到的结果，不是通用保证。目标已销毁后若 create
///   的区域、页表组、guest 槽或 ws id 资源不足，返回 NoSpace，目标不会回滚。
/// - grow（MEM-1）：Success + a1 = 新 region 大小（字节）。a2 = 额外
///   2MiB 单位数（≥1）。只许相邻空闲 HPA 扩展；id 0/1（kernel A / B2）
///   不可 grow。create 默认仍 2MiB；固定 W1 fixture 观察到的复用起点不是
///   任意布局下的保证。
/// - 错误：InvalidArg = op 越界 / op 0–6 且 a2≠0 / op 7 且 a2=0 /
///   id 越界（≥8）/ 对要求在位的操作传入空 id / id 0 的 destroy/restart /
///   id 0/1 的 grow；restart 的有效空 id 仍会直接尝试 create；
///   NoSpace = create/restart/grow 无空闲区域（grow = 无足够相邻空闲）/
///   页表组/guest 表槽/ws id（结构化拒绝，系统继续）。
pub const SYSCALL_WORKSPACE: u32 = 12;

/// workspace op：list（回复 guest 数 + 在位位图，字段表见 [`SYSCALL_WORKSPACE`]）。
pub const WS_OP_LIST: u32 = 0;
/// workspace op：status(id)（回复状态 + region_start）。
pub const WS_OP_STATUS: u32 = 1;
/// workspace op：create（空闲 HPA 区创建 guest + 探针镜像装载；回复新 ws id）。
pub const WS_OP_CREATE: u32 = 2;
/// workspace op：destroy(id)（真实回收；id 0 = kernel guest → InvalidArg）。
pub const WS_OP_DESTROY: u32 = 3;
/// workspace op：restart(id)（目标在位时先 destroy，再执行通用 create；回复新 ws id）。
pub const WS_OP_RESTART: u32 = 4;

// ---------------------------------------------------------------------------
// Task W2 追加（op 5/6；0–11 syscall 编号与 12 的既有 op 0–4 语义/布局
// 不可变）。调用方：/bin/ws 的 `switch` 子命令（op 5）与 service-shell
// （op 6——提示符 [A]/[B] 身份查询）。
// ---------------------------------------------------------------------------

/// workspace op：switch(id)——控制台前台切换（W2，2026-08-16）：前台 guest
/// 独占控制台输入（hivebase 的 getchar 转发只向前台 ws id 的 guest 内核
/// 交付真实字符；后台 guest 的 getchar 一律 NoData(-1)。**输出不受限制**
/// ——putchar 照常，仅输入路由）。a1 = 目标 ws id（必须在位；越界/不在位
/// → InvalidArg）。成功：a0 = Success、a1 = 0（前台已切换）。
pub const WS_OP_SWITCH: u32 = 5;
/// workspace op：self()——自身 ws id + 是否前台查询（W2，2026-08-16；
/// shell 提示符 [A]/[B] 的身份来源）。a1 忽略（转发 0）。
/// 成功：a0 = Success、a1 = self_id（位 0..8）| (是否前台 1/0)<<8。
/// 副作用（HS 侧，非契约字段）：非 0 ws id 的首次调用置「B workspace
/// 静默 boot 完成」信号（VERIFY 的 SRST 收口相位以之收口 B）；
/// ws 0 的调用在 NORMAL 下触发 B workspace 创建（boot 相位错开）。
pub const WS_OP_SELF: u32 = 6;

// ---------------------------------------------------------------------------
// Task MEM-1 追加（op 7；syscall 12 编号与 op 0–6 语义/布局不可变）。
// 调用方：/bin/ws 的 `grow` 子命令。内核只校验 op/a2 并转发 a2（不再
// 对 op 7 强制 a2=0）；语义在 HiveBase。
// ---------------------------------------------------------------------------

/// workspace op：grow(id, units)——把动态 guest 的 HPA 区域向高地址扩
/// `units` 个 2MiB（MEM-1，2026-08-18）。a1 = 目标 ws id（必须在位且
/// ≥2；id 0/1 → InvalidArg）；a2 = 额外单位数（必须 ≥1，0 → InvalidArg）。
/// 只扩展**紧邻**的空闲记录（不搬迁、不合并不跨越 in-use）。成功：
/// a0 = Success、a1 = 新 region 大小（字节）。相邻空闲不足 → NoSpace。
pub const WS_OP_GROW: u32 = 7;

// ---------------------------------------------------------------------------
// Task MEM-5 / W3 查询面（op 8；op 0–7 语义/布局不可变）。
// 不把 size 塞进 status 的 data>>8——会污染 W1 region 锚点。
// ---------------------------------------------------------------------------

/// workspace op：quota(id)——查询 guest 区域大小（MEM-5，2026-08-18）。
/// a1 = 目标 ws id（必须在位；越界/不在位 → InvalidArg）。a2 必须 0。
/// id 0/1 可查（kernel A / B 预留区）。成功：a0 = Success、a1 = size 字节。
pub const WS_OP_QUOTA: u32 = 8;

// ---------------------------------------------------------------------------
// Task MEM-6 / W3 调整面对偶（op 9；op 0–8 语义/布局不可变）。
// grow 的逆：只削高地址，剩余 ≥ 2MiB。
// ---------------------------------------------------------------------------

/// workspace op：shrink(id, units)——从高地址收回 `units` 个 2MiB
/// （MEM-6，2026-08-18）。a1 = 目标 ws id（必须在位且 ≥2；id 0/1 →
/// InvalidArg）；a2 = 收回单位数（必须 ≥1，0 → InvalidArg）。
/// 剩余必须 ≥ 2MiB（create 默认 / 探针起点）。成功：a0 = Success、
/// a1 = 新 region 大小（字节）。不够削 / 无空闲槽记账 → NoSpace。
pub const WS_OP_SHRINK: u32 = 9;

/// workspace guest 状态：Running（运行中/可轮转）。
pub const WS_STATE_RUNNING: u32 = 0;
/// workspace guest 状态：Dead（trap 终止——隔离负向路径）。
pub const WS_STATE_DEAD: u32 = 1;
/// workspace guest 状态：Done（正常收口）。
pub const WS_STATE_DONE: u32 = 2;

/// 死亡记录魔数（payload[0..4]，u32 LE）：与单字节命令编号空间正交
/// （服务层据魔数判别死亡记录——payload[0] 会与命令编号撞车，判别必须
/// 先于命令 match）。
pub const MAGIC_DEATH: u32 = 0xF1B0_0001;
/// 死亡记录 cause 偏移：payload[4..8] = `DeathCause`（u32 LE）。
pub const DEATH_CAUSE_OFF: usize = 4;

/// 死亡原因（F1b，D43；watch 死亡记录载荷，值固化不可变）。
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DeathCause {
    /// 进程经 exit syscall 死亡（协议路径末步或绕协议直接 exit）。
    Exit = 0,
    /// VU 致命 fault 死亡（非法指令 scause=2 / 用户态 load/store page
    /// fault 13/15 / 未知 syscall）。
    Fault = 1,
}

/// syscall 结构化错误（a0 返回；repr 与取值固化不可变，只可追加）。
/// 禁止空结果吞没：所有失败路径必须返回具体错误码并被调用方观察。
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// 成功。
    Success = 0,
    /// 接收方 pid 不存在（send 参数错误）。
    InvalidPid = 1,
    /// 接收方消息队列已满（非阻塞 send；阻塞 send 属演进项，不实现）。
    /// D1 起亦含「队列扩容申请失败（内核 IPC 池耗尽）」；E6 的池耗尽
    /// 回收重试与归因是 D2 的验证面，本步只保留该语义入口。
    QueueFull = 2,
    /// 进程表无空闲槽（process_create；Task D1 追加）。
    NoFreeSlot = 3,
    /// 参数非法：VA/GPA 未 2MiB 对齐、大小越界、perm 非法、GPA 越出
    /// workspace 窗口（process_create/map_block/unmap_block；Task D1 追加；
    /// PT-5：帧参数是 GPA）。
    InvalidArg = 4,
    /// 名字未注册（IPC 注册服务 lookup；Task D2 追加——最小可见性语义，
    /// 服务层名字注册表经真实 IPC 查询，见 sos-services/src/bin/service_ipc_reg.rs）。
    NotFound = 5,
    /// 权限不足（Task G 追加，D45）：cap_query 目标进程既无快照权也无
    /// 有效临时授权（服务层 Capability 语义；内核不承载权限语义）。
    CapDenied = 6,
    /// 授权已过期（Task G 追加，D45）：cap_query 目标进程的临时授权
    /// deadline ≤ 当前 rdtime（每次检查真实过期，过期授权即被消费；
    /// 与 CapDenied 结构化区分）。
    CapExpired = 7,
    /// 无输入数据（Task J 追加，D47）：getchar（syscall 11）当前无字符
    /// 可读（SBI legacy console_getchar 返回 -1 的映射）。非阻塞语义的
    /// 结构化表达，与「字符存在」的 Success 区分；禁止空结果吞没。
    NoData = 8,
    /// 空闲资源耗尽（Task W1 追加）：workspace create/restart 无空闲
    /// guest 区域/页表组/guest 表槽/ws id（HS 侧结构化拒绝的映射，
    /// 系统继续运行）。与 NoFreeSlot（进程表）语义正交——本码覆盖
    /// workspace（HS guest 表/区域分配器）空间耗尽。
    NoSpace = 9,
}

/// IPC 消息：定长载荷 + sender/recver 标识（D31）。
///
/// 布局（`#[repr(C)]`，汇编进程按以下偏移硬编码，互指）：
/// - sender  @ offset 0（u32，内核在 send 时填写发送方 pid）
/// - recver  @ offset 4（u32，内核填写接收方 pid）
/// - payload @ offset 8（[u8; 32] 定长载荷，进程自定内容）
/// - 总大小 = 40 字节
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Message {
    pub sender: u32,
    pub recver: u32,
    pub payload: [u8; 32],
}

impl Message {
    /// 空消息（payload 全零）。
    pub const fn new() -> Self {
        Self {
            sender: 0,
            recver: 0,
            payload: [0; 32],
        }
    }
}

/// Message 大小与布局的编译期校验（契约固化的一部分）。
const _: () = {
    assert!(core::mem::size_of::<Message>() == 40);
    assert!(core::mem::offset_of!(Message, sender) == 0);
    assert!(core::mem::offset_of!(Message, recver) == 4);
    assert!(core::mem::offset_of!(Message, payload) == 8);
};

pub mod caller_user_scope;

pub mod environment_service;
pub mod environment_actions;

pub mod vfs_service;
