//! `shared` —— ScriptOS 跨层公共契约。
//!
//! 仅承载微内核与用户态服务/底座共享的常量、错误码与 IPC 消息布局，不含任何运行时状态或策略实现。

#![no_std]

pub mod startup;
pub mod app_fs;
pub mod sched;
pub mod stdin;
pub mod stdout;

pub use sched::{
    WEIGHT_PROC_BG, WEIGHT_PROC_FG, WEIGHT_PROC_MAX, WEIGHT_PROC_MIN, WEIGHT_PROC_NORMAL,
};

/// 单 Workspace 进程表最大槽位数（`0 = idle`，`1..MAX_PROCS` 为服务与用户进程）。
pub const MAX_PROCS: usize = 32;
/// 常驻系统服务最大 PID（`1=pm, 2=mm, 3=ipc-reg, 4=store, 5=blk, 6=vfs, 7=assembler, 8=net`）。
pub const SERVICE_PID_MAX: usize = 8;
/// 首个非系统服务 PID（`9 = shell`，`10..MAX_PROCS` 为用户态命令/流水线/后台作业）。
pub const FIRST_NON_SERVICE_PID: usize = SERVICE_PID_MAX + 1;
/// 微内核静态流式环形管道池容量（`8 × 4 KiB = 32 KiB`，有效 `pipe_id` 为 `1..=MAX_PIPES`）。
pub const MAX_PIPES: usize = 8;
/// 单条内核管道环形缓冲字节容量（4 KiB）。
pub const PIPE_BUF_SIZE: usize = 4096;

/// 引导期预重定位 4 KiB W^X 根服务包（`PM` + `MM`）契约，零内核 ELF 解析器。
pub mod boot_bundle {
    /// 4 KiB 描述符页魔数（`"SOSBOOT\x01"`）。
    pub const BOOT_BUNDLE_MAGIC: [u8; 8] = *b"SOSBOOT\x01";
    /// `IDLE_PID(0)` 单页 4 KiB RX 桩物理页 GPA。
    pub const IDLE_CODE_GPA: usize = 0x8520_0000;
    /// `boot-services.bin` 装入起始 GPA（紧随 `IDLE_CODE_GPA` 之后）。
    pub const BOOT_BUNDLE_GPA: usize = 0x8520_1000;
    /// 单个引导根服务最大预重定位 4 KiB 页数（120 页 = 480 KiB，描述符整页 `<= 4096 B`）。
    pub const BOOT_MAX_PAGES: usize = 120;

    /// 单个 4 KiB W^X 预重定位页描述符（16 B）。
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct BootPageDesc {
        pub va: u64,
        /// 相对 `IDLE_CODE_GPA`（`0x8520_0000`）的 4 KiB 页帧索引（`>= 2`）。
        pub gpa_page_idx: u32,
        /// 页权限（`PAGE_PERM_R | PAGE_PERM_RW | PAGE_PERM_RX`，严禁 `W|X`）。
        pub perm: u32,
    }

    impl BootPageDesc {
        pub const ZERO: Self = Self {
            va: 0,
            gpa_page_idx: 0,
            perm: 0,
        };
    }

    /// 单个引导根服务（`PM` 或 `MM`）的完整页映射清单（1944 B）。
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct BootProcDesc {
        pub entry_va: u64,
        pub user_sp: u64,
        pub page_count: u32,
        pub _pad: u32,
        pub pages: [BootPageDesc; BOOT_MAX_PAGES],
    }

    impl BootProcDesc {
        pub const ZERO: Self = Self {
            entry_va: 0,
            user_sp: 0,
            page_count: 0,
            _pad: 0,
            pages: [BootPageDesc::ZERO; BOOT_MAX_PAGES],
        };
    }

    /// `0x8520_1000` 首帧 4 KiB 引导包头（3920 B <= 4096 B）。
    /// `total_boot_pages` 统计自 `0x8520_0000` 起被 `idle` + 描述符页 + `PM` + `MM` 占用的总 4 KiB 页数，
    /// 供 `service-mm` 启动时精确钉住首块 `0x8520_0000..0x8540_0000` 的前 `total_boot_pages` 页，并将其余空闲页纳入 4 KiB 页池。
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct BootBundleHeader {
        pub magic: [u8; 8],
        pub total_boot_pages: u32,
        pub reserved0: u32,
        pub reserved1: [u64; 2],
        pub pm: BootProcDesc,
        pub mm: BootProcDesc,
    }

    const _: () = {
        assert!(core::mem::size_of::<BootPageDesc>() == 16);
        assert!(core::mem::size_of::<BootProcDesc>() == 24 + BOOT_MAX_PAGES * 16);
        assert!(core::mem::size_of::<BootBundleHeader>() <= 4096);
    };
}

/// QEMU virt MMIO pages used by HiveBase and the interactive Workspace drivers.
pub mod virt_mmio {
    pub const UART: usize = 0x1000_0000;
    pub const NET: usize = 0x1000_8000; // virtio slot 7
    /// [Workspace A/B][FAT/CAS], virtio slots 3–6.
    pub const BLOCK: [[usize; 2]; 2] = [[0x1000_4000, 0x1000_5000], [0x1000_6000, 0x1000_7000]];
}

/// 控制台字符输出（a0 = ASCII/UTF-8 字节）。
pub const SYSCALL_PRINT: u32 = 1;
/// 主动让出当前时间片（a0 = 0 立即轮转不休眠；a0 > 0 允许内核在无其他就绪进程时 `wfi` 休眠至多 `a0` ticks）。
pub const SYSCALL_YIELD: u32 = 2;
/// 非阻塞 IPC 发送：a0 = 接收方 pid，a1 = `*const Message`。
pub const SYSCALL_IPC_SEND: u32 = 3;
/// 阻塞式 IPC 接收：a0 = `*mut Message`。空队列时挂起等待，投递时唤醒回填。
pub const SYSCALL_IPC_RECV: u32 = 4;
/// 创建进程原语：a0 = 镜像 GPA，a1 = 镜像大小（<= 2MiB），a2 = 目标用户 VA。
/// 成功：a0 = Success，a1 = 新 pid。
pub const SYSCALL_PROCESS_CREATE: u32 = 5;
/// 映射 2MiB 区块原语：a0 = pid，a1 = 用户 VA，a2 = GPA，a3 = perm（bit0=R, bit1=W, bit2=X）。
pub const SYSCALL_MAP_BLOCK: u32 = 6;
/// 解除 2MiB 区块映射原语：a0 = pid，a1 = 用户 VA（幂等）。
pub const SYSCALL_UNMAP_BLOCK: u32 = 7;
/// 退出当前进程，释放独立地址空间与消息队列槽位。a0 的低 32 位是正常退出码。
pub const SYSCALL_PROCESS_EXIT: u32 = 8;
/// 死亡观察注册/清除：a0 = 目标 pid，a1 = WATCH_OP_*。
pub const SYSCALL_WATCH: u32 = 9;
/// 读取单调时钟（mtime ticks）：返回 a0 = 低 32 位，a1 = 高 32 位。
pub const SYSCALL_TIME: u32 = 10;
/// 非阻塞控制台输入：有字符返回 (Success, byte)，无字符返回 (NoData, 0)。
pub const SYSCALL_GETCHAR: u32 = 11;
/// Workspace 操作转发（VS 微内核校验参数后经 ecall 转发给 HS 层 HiveBase）：
/// a0 = WS_OP_*，a1 = 目标 ws_id，a2 = 参数（grow/shrink 传 2MiB 块数，daemon 传 0|1，其余为 0）。
pub const SYSCALL_WORKSPACE: u32 = 12;
/// 映射单个 4KiB 物理页（强制 W^X，禁止同时置 W 与 X）：
/// a0 = pid，a1 = 4KiB 对齐用户 VA，a2 = 4KiB 对齐 GPA，a3 = perm（R=1, RW=3, RX=5）。
pub const SYSCALL_MAP_PAGE: u32 = 13;
/// 解除单个 4KiB 页映射（用于释放页或构造未映射 Guard Page）：a0 = pid，a1 = 4KiB 对齐用户 VA。
pub const SYSCALL_UNMAP_PAGE: u32 = 14;
/// 启动处于 Suspended 装配态的进程（配合 `process_create(0, 0, entry_va)` 按需装载完 4KiB 页后原子就绪）：
/// a0 = pid，a1 = 入口虚拟地址 `entry_va`，a2 = 初始用户栈顶 `user_sp`（0 表示保持原值）。
pub const SYSCALL_PROCESS_START: u32 = 15;
/// 铸造指向存活目标进程的轻量级能力句柄（绑定目标槽位当前 `generation`，防御 PID 复用 ABA）：
/// a0 = target_pid，a1 = rights（`HANDLE_RIGHT_*`）。成功：a0 = Success，a1 = handle_slot。
pub const SYSCALL_HANDLE_MINT: u32 = 16;
/// 经能力句柄发送 IPC 或探活：a0 = handle_slot，a1 = `*const Message`（`0` 表示仅校验目标进程同代存活，不入队空消息）。
pub const SYSCALL_HANDLE_SEND: u32 = 17;
/// 受控能力句柄转授（仅允许权限单调收窄 `new_rights ⊆ rights`，且源句柄须含 `HANDLE_RIGHT_GRANT`）：
/// a0 = handle_slot，a1 = dst_pid，a2 = new_rights。成功：a0 = Success，a1 = dst_handle_slot。
pub const SYSCALL_HANDLE_GRANT: u32 = 18;
/// 显式销毁本进程持有的能力句柄槽：a0 = handle_slot。
pub const SYSCALL_HANDLE_DROP: u32 = 19;
/// 中止并回收非运行态的用户进程（`Suspended`/`Ready`/`WaitingIpc`/`Faulted`，需 `KCAP_PROC`，禁止中止根服务；不触发死亡通知，保留代数防 ABA）：a0 = pid。
pub const SYSCALL_PROCESS_ABORT: u32 = 20;
/// 缺页挂起回复原语（需 `KCAP_PROC`）：a0 = target_pid，a1 = `FAULT_ACTION_RESUME(0) | FAULT_ACTION_KILL(1)`。
pub const SYSCALL_FAULT_REPLY: u32 = 21;
/// 查询目标进程内核遥测计数（需 `KCAP_PROC`）：a0 = target_pid，a1 = out_va（写入 5×u64 LE，40 字节：`[ipc_sent, ipc_recv, ipc_bytes, syscalls, page_faults]`）；成功时 a1 = 进程状态码。
pub const SYSCALL_PROC_METRICS: u32 = 22;
/// 内核/系统服务日志写入（仅限引导与系统服务 `pid < SHELL_PID`，普通用户应用/包返回 `CapDenied`）：
/// a0 = 用户态缓冲区 VA，a1 = 字节长度（<= 4096）。内核校验可读页后分片转发至 HiveBase `WS_OP_KLOG_WRITE`。
pub const SYSCALL_KLOG: u32 = 23;
/// 进程注意力权重查询/调节（需 `KCAP_PROC`）：
/// a0 = target_pid，a1 = weight（`0` = 查询生效权重，`1..=10_000` = 设置基础权重）；
/// 成功：a0 = Success，a1 = 当前生效权重。
pub const SYSCALL_PROC_ATTENTION: u32 = 24;
/// 微内核流式环形管道原语（`a0 = PIPE_OP_*`, `a1..a3` = 操作参数）：
/// - `PIPE_OP_CREATE(1)`（需 `KCAP_PROC`）：`a1 = reader_pid`, `a2 = writer_pid` -> `a1 = pipe_id (1..=MAX_PIPES)`；
/// - `PIPE_OP_READ(2)`：`a1 = pipe_id`, `a2 = buf_va`, `a3 = max_len` -> `a1 = bytes_read`（`0` = EOF）；
/// - `PIPE_OP_WRITE(3)`：`a1 = pipe_id`, `a2 = buf_va`, `a3 = len` -> `a1 = bytes_written`（无读端返回 `BrokenPipe`）；
/// - `PIPE_OP_CLOSE(4)`：`a1 = pipe_id`, `a2 = PIPE_END_READ(0) | PIPE_END_WRITE(1)`。
pub const SYSCALL_PIPE: u32 = 25;
/// 单 Workspace 线程表最大槽位数（`0 = idle` 执行流，`1..MAX_THREADS` 为系统服务与用户进程线程）。
pub const MAX_THREADS: usize = 64;
/// 单进程并发存活/待回收线程槽上限（1 个主线程 + 最多 15 个子线程）。
pub const MAX_THREADS_PER_PROC: usize = 16;
/// 子线程弹性栈区槽位数（`slot = 0..16`，每槽 64 KiB，合计 1 MiB 落于单张 Sv39 L0 页表窗口内）。
pub const MAX_CHILD_THREAD_SLOTS: usize = 16;

/// 用户态外设中断能力绑定、阻塞等待与 PLIC 重使能原语（`a0 = IRQ_OP_*`, `a1..a2` = 操作参数）：
/// - `IRQ_OP_BIND(1)`（需 `KCAP_DEV_MAP`）：`a1 = irq (1..64)`, `a2 = owner_pid (0=解绑)`；
/// - `IRQ_OP_WAIT(2)`（仅限 `irq_owner[irq] == cur_pid`）：`a1 = irq`, `a2 = timeout_ticks (0=无限等待)` -> 触发返回 `(Success, 1)`，超时返回 `(NoData, 0)`；
/// - `IRQ_OP_ACK(3)`（仅限 `irq_owner[irq] == cur_pid`）：`a1 = irq` -> 通知 HS HiveBase 在 PLIC 中重新取消遮罩。
pub const SYSCALL_IRQ: u32 = 26;
/// 微内核线程生命周期与控制多路复用原语（`ADR-T10`：`a0 = THREAD_OP_*`, `a1..a5` = 操作参数）：
/// - `THREAD_OP_SPAWN(1)`：在调用方自身进程地址空间内创建新线程（`a1=entry_va, a2=stack_sp, a3=tls_tp, a4=arg0, a5=flags | (isa_tag << 8)`）-> `(Success, tref)`；
/// - `THREAD_OP_EXIT(2)`：退出当前线程（`a1 = exit_code_u32`；若为进程末线程则自动转为整进程正常退出）；
/// - `THREAD_OP_JOIN(3)`：阻塞等待同进程目标非 Detached 子线程 `a1 = tref` 退出并回收其 TCB -> `(Success, exit_code)`；
/// - `THREAD_OP_SELF(4)`：查询当前 `(pid, tref)` -> `(Success, (pid << 24) | tref)`；
/// - `THREAD_OP_CTL(5)`：线程元数据查询、设置 `IsaTag` 或在进程权重上限内调节相对注意力权重（`a1=tref_or_tid, a2=THREAD_CTL_*, a3=val`）；
/// - `THREAD_OP_IPC_TRY_RECV(6)`：从本进程 `MessageQueue` 非阻塞取消息（`a1 = *mut Message`，空队列立即返回 `NoData`，供用户态协程执行器轮询）。
pub const SYSCALL_THREAD: u32 = 27;
/// 微内核零对象分配原子等待/唤醒原语（`ADR-T10`：`a0 = FUTEX_OP_*`，按物理字节地址 `GPA` 索引，天然贯通同进程多线程与跨进程共享内存页）：
/// - `FUTEX_OP_WAIT(1)`：`a1=u32_va (4B对齐), a2=expected_u32, a3=timeout_ticks (0=无限)` -> 唤醒 `(Success, 0)` / 值已变 `(Success, 1)` / 超时 `(NoData, 0)`；
/// - `FUTEX_OP_WAKE(2)`：`a1=u32_va, a2=max_wake` -> `(Success, woken_count)`；
/// - `FUTEX_OP_REQUEUE(3)`：`a1=src_va, a2=dst_va, a3=wake_n, a4=move_n` -> `(Success, woken_count)`。
pub const SYSCALL_FUTEX: u32 = 28;

/// `SYSCALL_PIPE` 操作码与端点标识。
pub const PIPE_OP_CREATE: u32 = 1;
pub const PIPE_OP_READ: u32 = 2;
pub const PIPE_OP_WRITE: u32 = 3;
pub const PIPE_OP_CLOSE: u32 = 4;
pub const PIPE_END_READ: u32 = 0;
pub const PIPE_END_WRITE: u32 = 1;

/// `SYSCALL_IRQ` 操作码与中断号上限（`1..MAX_IRQS` 对应 64 位掩码 `1u64 << irq`）。
pub const IRQ_OP_BIND: u32 = 1;
pub const IRQ_OP_WAIT: u32 = 2;
pub const IRQ_OP_ACK: u32 = 3;
pub const MAX_IRQS: usize = 64;

/// `SYSCALL_THREAD` 子操作码、派生标志与控制码。
pub const THREAD_OP_SPAWN: u32 = 1;
pub const THREAD_OP_EXIT: u32 = 2;
pub const THREAD_OP_JOIN: u32 = 3;
pub const THREAD_OP_SELF: u32 = 4;
pub const THREAD_OP_CTL: u32 = 5;
pub const THREAD_OP_IPC_TRY_RECV: u32 = 6;

/// `THREAD_OP_SPAWN` 标志位（传入 `a5` 低 8 位）。
pub const THREAD_FLAG_DETACHED: usize = 1 << 0;
pub const THREAD_FLAG_CLEAR_TID: usize = 1 << 1;
pub const THREAD_FLAGS_ALL: usize = THREAD_FLAG_DETACHED | THREAD_FLAG_CLEAR_TID;

/// `THREAD_OP_CTL` 控制子操作码（传入 `a2`）。
pub const THREAD_CTL_GET_INFO: usize = 0;
pub const THREAD_CTL_SET_ISA: usize = 1;
pub const THREAD_CTL_SET_WEIGHT: usize = 2;

/// 线程指令集 / 执行类别标签（`IsaTag`，源自早期归档异构调度设计，编码于 `THREAD_OP_SPAWN` `a5[15:8]`）。
pub const ISA_TAG_RV64GC: u8 = 0;
pub const ISA_TAG_RV64V: u8 = 1;
pub const ISA_TAG_WASM32: u8 = 2;
pub const ISA_TAG_ACCEL: u8 = 3;
pub const ISA_TAG_MAX: u8 = 3;

/// 内核线程状态码（与 `sos-kernel::proc::ThreadState` `#[repr(u8)]` 严格 1:1 对齐）。
pub const THREAD_STATE_FREE: u8 = 0;
pub const THREAD_STATE_READY: u8 = 1;
pub const THREAD_STATE_RUNNING: u8 = 2;
pub const THREAD_STATE_WAITING_IPC: u8 = 3;
pub const THREAD_STATE_SUSPENDED: u8 = 4;
pub const THREAD_STATE_FAULTED: u8 = 5;
pub const THREAD_STATE_BLOCKED_PIPE_R: u8 = 6;
pub const THREAD_STATE_BLOCKED_PIPE_W: u8 = 7;
pub const THREAD_STATE_BLOCKED_IRQ: u8 = 8;
pub const THREAD_STATE_BLOCKED_FUTEX: u8 = 9;
pub const THREAD_STATE_BLOCKED_JOIN: u8 = 10;
pub const THREAD_STATE_ZOMBIE: u8 = 11;

#[inline]
pub const fn isa_tag_label(tag: u8) -> &'static str {
    match tag {
        ISA_TAG_RV64GC => "rv64gc",
        ISA_TAG_RV64V => "rv64v",
        ISA_TAG_WASM32 => "wasm32",
        ISA_TAG_ACCEL => "accel",
        _ => "unknown",
    }
}

#[inline]
pub const fn isa_tag_name(tag: u8) -> &'static str {
    isa_tag_label(tag)
}

/// 打包/解包防 ABA 代际线程引用 `tref = ((tid_gen as usize) << 8) | (tid & 0xFF)`。
#[inline]
pub const fn pack_tref(tid: usize, tid_gen: u16) -> usize {
    ((tid_gen as usize) << 8) | (tid & 0xFF)
}

#[inline]
pub const fn unpack_tref(tref: usize) -> (usize, u16) {
    (tref & 0xFF, ((tref >> 8) & 0xFFFF) as u16)
}

/// `THREAD_CTL_GET_INFO` 返回的 64 位线程状态快照字编解码（零指针拷贝）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThreadInfoSnap {
    pub tid: u8,
    pub pid: u8,
    pub state: u8,
    pub isa_tag: u8,
    pub eff_weight: u16,
    pub tid_gen: u16,
}

impl ThreadInfoSnap {
    #[inline]
    pub const fn state_name(&self) -> &'static str {
        match self.state {
            THREAD_STATE_FREE => "Free",
            THREAD_STATE_READY => "Ready",
            THREAD_STATE_RUNNING => "Running",
            THREAD_STATE_WAITING_IPC => "WaitIPC",
            THREAD_STATE_SUSPENDED => "Suspend",
            THREAD_STATE_FAULTED => "Faulted",
            THREAD_STATE_BLOCKED_PIPE_R => "PipeRd",
            THREAD_STATE_BLOCKED_PIPE_W => "PipeWr",
            THREAD_STATE_BLOCKED_IRQ => "WaitIRQ",
            THREAD_STATE_BLOCKED_FUTEX => "Futex",
            THREAD_STATE_BLOCKED_JOIN => "Join",
            THREAD_STATE_ZOMBIE => "Zombie",
            _ => "Unknown",
        }
    }
    #[inline]
    pub const fn pack(self) -> u64 {
        (self.tid as u64)
            | ((self.pid as u64) << 8)
            | ((self.state as u64) << 16)
            | ((self.isa_tag as u64) << 24)
            | ((self.eff_weight as u64) << 32)
            | ((self.tid_gen as u64) << 48)
    }

    #[inline]
    pub const fn unpack(word: u64) -> Self {
        Self {
            tid: (word & 0xFF) as u8,
            pid: ((word >> 8) & 0xFF) as u8,
            state: ((word >> 16) & 0xFF) as u8,
            isa_tag: ((word >> 24) & 0xFF) as u8,
            eff_weight: ((word >> 32) & 0xFFFF) as u16,
            tid_gen: ((word >> 48) & 0xFFFF) as u16,
        }
    }
}

/// `SYSCALL_FUTEX` 子操作码与等待唤醒原因码。
pub const FUTEX_OP_WAIT: u32 = 1;
pub const FUTEX_OP_WAKE: u32 = 2;
pub const FUTEX_OP_REQUEUE: u32 = 3;
pub const FUTEX_WAIT_WOKEN: usize = 0;
pub const FUTEX_WAIT_MISMATCH: usize = 1;

/// `SYSCALL_FAULT_REPLY` 动作码。
pub const FAULT_ACTION_RESUME: u32 = 0;
pub const FAULT_ACTION_KILL: u32 = 1;

/// 4KiB 弹性主用户栈与硬件护栏页虚拟地址契约（`sos-kernel` 与 `sos-services` 单一事实源）。
/// - 初始映射顶部 2 页（8 KiB：`0x402F_E000..0x4030_0000`）；
/// - 按需经微内核 `MAGIC_PAGE_FAULT` 上调弹性扩容至最多 16 页（64 KiB：`0x402F_0000..0x4030_0000`）；
/// - `USER_STACK_GUARD_VA`（`0x402E_F000`）永久未映射作为硬件护栏页。
pub const USER_STACK_TOP_VA: usize = 0x4030_0000;
pub const USER_STACK_ELASTIC_MIN_VA: usize = 0x402F_0000;
pub const USER_STACK_GUARD_VA: usize = 0x402E_F000;

/// 子线程弹性栈区虚拟地址契约（`ADR-T10`：`0x4140_0000..0x4150_0000`，共 16 槽 × 64 KiB = 1 MiB，
/// 2 MiB 对齐，与 `0x4040_0000..0x4120_0000` 工作/目录区及 `0x4200_0000+` RAMDISK/ASLR/堆区零重叠）：
/// - 每槽底部 4 KiB（`slot_base..slot_base + 0x1000`）永久未映射作为硬件 Guard Page；
/// - 顶部 15 页（60 KiB：`slot_base + 0x1000..slot_base + 0x1_0000`）为显式承诺弹性栈区（初始物化栈顶 2 页 = 8 KiB，预承诺 13 页 = 52 KiB）。
pub const THREAD_STACK_ARENA_BASE_VA: usize = 0x4140_0000;
pub const THREAD_STACK_SLOT_STRIDE: usize = 0x0001_0000;
pub const THREAD_STACK_ARENA_END_VA: usize =
    THREAD_STACK_ARENA_BASE_VA + MAX_CHILD_THREAD_SLOTS * THREAD_STACK_SLOT_STRIDE;
pub const THREAD_STACK_TOTAL_PAGES: usize = 15;
pub const THREAD_STACK_INITIAL_PAGES: usize = 2;
pub const THREAD_STACK_RESERVE_PAGES: usize =
    THREAD_STACK_TOTAL_PAGES - THREAD_STACK_INITIAL_PAGES;

#[inline]
pub const fn thread_stack_guard_va(slot: usize) -> usize {
    THREAD_STACK_ARENA_BASE_VA + slot * THREAD_STACK_SLOT_STRIDE
}

#[inline]
pub const fn thread_stack_elastic_min_va(slot: usize) -> usize {
    thread_stack_guard_va(slot) + 4096
}

#[inline]
pub const fn thread_stack_top_va(slot: usize) -> usize {
    thread_stack_guard_va(slot) + THREAD_STACK_SLOT_STRIDE
}

/// 若 `va` 落在子线程栈区 `[0x4140_0000, 0x4150_0000)` 内，返回 `Some((slot_idx, is_guard_page))`。
#[inline]
pub const fn thread_stack_slot_of_va(va: usize) -> Option<(usize, bool)> {
    if va < THREAD_STACK_ARENA_BASE_VA || va >= THREAD_STACK_ARENA_END_VA {
        return None;
    }
    let rel = va - THREAD_STACK_ARENA_BASE_VA;
    let slot = rel / THREAD_STACK_SLOT_STRIDE;
    let in_slot = rel % THREAD_STACK_SLOT_STRIDE;
    Some((slot, in_slot < 4096))
}

/// 页权限位（供 `map_page` / `map_block` 使用）。
pub const PAGE_PERM_R: usize = 0b001;
pub const PAGE_PERM_RW: usize = 0b011;
pub const PAGE_PERM_RX: usize = 0b101;

/// 能力句柄权限位。
pub const HANDLE_RIGHT_SEND: usize = 1 << 0;
pub const HANDLE_RIGHT_GRANT: usize = 1 << 1;
pub const HANDLE_RIGHTS_ALL: usize = HANDLE_RIGHT_SEND | HANDLE_RIGHT_GRANT;

/// watch 操作：注册当前调用者为目标进程的死亡观察者。
pub const WATCH_OP_REGISTER: u32 = 0;
/// watch 操作：清除当前调用者在目标进程上的观察注册。
pub const WATCH_OP_CLEAR: u32 = 1;

/// Workspace 操作码。
pub const WS_OP_LIST: u32 = 0;
pub const WS_OP_STATUS: u32 = 1;
pub const WS_OP_CREATE: u32 = 2;
pub const WS_OP_DESTROY: u32 = 3;
pub const WS_OP_RESTART: u32 = 4;
pub const WS_OP_SWITCH: u32 = 5;
pub const WS_OP_SELF: u32 = 6;
/// `WS_OP_DESTROY(WS_DESTROY_POWEROFF_ALL, 0)` 哨兵：由持有 `KCAP_PROC` 的交互工作区 `service-pm`
/// 发起全机多 Workspace 协同优雅下电（自动解冻并唤醒其余存活交互工作区并发排空刷盘，全部完成后再触发物理 `SBI SRST`）。
pub const WS_DESTROY_POWEROFF_ALL: usize = 0x5057_4F46;
/// `WS_OP_SELF` 返回值 bit 8：当前调用方工作区处于前台。
pub const WS_SELF_FLAG_FOREGROUND: usize = 1 << 8;
/// `WS_OP_SELF` 返回值 bit 9：Hypervisor 已进入全机优雅下电排空阶段（所有存活交互工作区应立即刷盘并级联停机）。
pub const WS_SELF_FLAG_POWEROFF: usize = 1 << 9;
pub const WS_OP_GROW: u32 = 7;
pub const WS_OP_QUOTA: u32 = 8;
pub const WS_OP_SHRINK: u32 = 9;
/// VU 发送整帧：a1 = dst | (len << 8)，a2..a5 为小端载荷字。VS 在一次陷入内向 HS 分片提交。
pub const WS_OP_CHAN_SEND: u32 = 10;
/// VU 非阻塞接收整帧：成功时 a1 = src | (len << 8)，a2..a5 返回有效载荷字。VS 从 HS 分片读取。
pub const WS_OP_CHAN_RECV: u32 = 11;
/// 查询指定 Workspace 的受控通道性能指标与并行执行统计。
pub const WS_OP_CHAN_METRICS: u32 = 12;
/// 冻结后台非前台 Workspace（a1 = 目标 ws_id，0 CPU 时间片、0 宿主时钟中断）。
pub const WS_OP_FREEZE: u32 = 13;
/// 解冻已冻结 Workspace（a1 = 目标 ws_id，恢复调度与定时器）。
pub const WS_OP_THAW: u32 = 14;
/// 配置 Workspace 后台守护模式（a1 = 目标 ws_id，a2 = 0 关 | 1 开；开启后切后台不自动冻结）。
pub const WS_OP_DAEMON: u32 = 15;
/// 查询前台切换单调代次（只读、所有用户进程可调用；每次 `WS_OP_SWITCH` 改变前台时单调递增）。
pub const WS_OP_FG_EPOCH: u32 = 16;
/// 转储指定 Workspace 的虚拟控制台 4KiB 环形缓冲（需 `KCAP_PROC`；a1 = target_ws_id，a2 = clear(0|1)；返回 a1 = 转储字节数）。
pub const WS_OP_VCON_DUMP: u32 = 17;
/// 原子消费调用方 Workspace 挂起的前台 `Ctrl-C` (`0x03`) 中断标志（VS 微内核内部调用；返回 a1 = 0|1）。
pub const WS_OP_TAKE_INTR: u32 = 18;
/// 向调用方 Workspace 的 16 KiB `dmesg` 环形日志缓冲追加 1..=8 字节（a1 = LE 打包 u64 字节，a2 = len(1..=8)；VS 微内核内部调用，零指针翻译）。
pub const WS_OP_KLOG_WRITE: u32 = 19;
/// 转储调用方 Workspace 的 16 KiB `dmesg` 环形日志缓冲到前台 UART（需 `KCAP_PROC`；a1 = clear(0|1)，a2 = 0；返回 a1 = 转储字节数）。
pub const WS_OP_KLOG_DUMP: u32 = 20;
/// 设置/清除指定存活 Workspace 的自定义 ASCII 名称（1..=16 字节 `[a-zA-Z0-9_-]`，空串清除）：
/// a1 = ws_id，a2 = name_lo_le_u64，a3 = name_hi_le_u64（需 `KCAP_PROC`，零指针翻译）。
pub const WS_OP_SET_NAME: u32 = 21;
/// 查询指定 Workspace 自定义名称半字（只读、所有用户进程可调用）：
/// a1 = ws_id，a2 = half（0 => lo8 LE u64，1 => hi8 LE u64；未命名返回 0）。
pub const WS_OP_GET_NAME: u32 = 22;
/// 设置指定存活 Workspace 的基础注意力权重（`1..=10_000`，需 `KCAP_PROC`）：
/// a1 = ws_id，a2 = weight。
pub const WS_OP_SET_WEIGHT: u32 = 23;
/// 查询指定 Workspace 的注意力调度器遥测字段（只读、所有用户进程可调用）：
/// a1 = ws_id，a2 = field：
/// - `0`: `(base_weight & 0xffff) | ((eff_weight & 0xffff) << 16) | ((last_hart & 0xff) << 32)`
/// - `1`: `migrations`
/// - `2`: `nvcsw`
/// - `3`: `sum_exec_ticks`
pub const WS_OP_SCHED_INFO: u32 = 24;
/// 将调用方 Workspace 内的 Guest 物理地址（GPA）经当前 G 阶段（`hgatp`）页表翻译为宿主物理地址（HPA，供 VirtIO DMA 环使用）：
/// a1 = gpa，a2 = 0（需 `KCAP_PROC`）；返回 a1 = hpa。
pub const WS_OP_GPA_TO_HPA: u32 = 25;
/// 查询 HS 启动期经 FDT 发现的硬件设备拓扑与实时 PLIC 中断计数（零指针翻译，`a1 = DEV_QUERY_*`, `a2 = 0`）。
pub const WS_OP_DEV_INFO: u32 = 26;
/// 原子消费调用方 Workspace 挂起的外部外设中断 64 位掩码并在清零后复位 `HVIP.VSEIP`（VS 微内核内部调用）。
pub const WS_OP_IRQ_CONSUME: u32 = 27;
/// 在 VU 驱动写完外设 `INTERRUPT_ACK` 后请求 HS 重新使能该 Workspace 归属的 PLIC 中断线（`a1 = irq`, `a2 = 0`）。
pub const WS_OP_IRQ_ACK: u32 = 28;
/// Workspace 邮箱一帧最多包含四个 64 位字。
pub const WS_FRAME_MAX: usize = 32;

/// `WS_OP_DEV_INFO` 硬件拓扑寄存器编码契约（HS `hivebase`、`service-pm` 与 `/bin/lsdev` 共享单一事实源）。
pub mod dev_info {
    pub const DEV_CLASS_PLIC: u8 = 1;
    pub const DEV_CLASS_UART: u8 = 2;
    pub const DEV_CLASS_VIRTIO_BLK: u8 = 3;
    pub const DEV_CLASS_VIRTIO_NET: u8 = 4;
    pub const DEV_CLASS_VIRTIO_OTHER: u8 = 5;

    /// 设备由 HS Hypervisor 独占（如 PLIC、UART0），绝不直接映射给任何 Guest 用户态。
    pub const DEV_OWNER_HS: u8 = 0xFF;
    /// 设备已发现但尚未分配给任何交互式 Workspace。
    pub const DEV_OWNER_NONE: u8 = 0xFE;
    /// 工作区槽位未绑定该类 VirtIO 设备。
    pub const DEV_IDX_NONE: u8 = 0xFF;

    /// FDT 静态设备表最大条目数（QEMU `virt` 含 1 PLIC + 1 UART + 最多 8 VirtIO MMIO = 10 条）。
    pub const MAX_DISCOVERED_DEVS: usize = 16;

    pub const DEV_QUERY_SUMMARY: usize = 0;
    pub const DEV_QUERY_WORD0_BASE: usize = 0x100;
    pub const DEV_QUERY_WORD1_BASE: usize = 0x200;
    pub const DEV_QUERY_WS_ASSIGN_BASE: usize = 0x300;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DevSummary {
        pub dev_count: u8,
        pub cpu_count: u8,
        pub via_dtb: bool,
        pub ram_mib: u16,
        pub timebase_hz: u32,
    }

    impl DevSummary {
        pub const fn pack(self) -> u64 {
            (self.dev_count as u64)
                | (((self.cpu_count & 0x7f) as u64) << 8)
                | ((self.via_dtb as u64) << 15)
                | ((self.ram_mib as u64) << 16)
                | ((self.timebase_hz as u64) << 32)
        }

        pub const fn unpack(word: u64) -> Self {
            Self {
                dev_count: (word & 0xff) as u8,
                cpu_count: ((word >> 8) & 0x7f) as u8,
                via_dtb: ((word >> 15) & 1) != 0,
                ram_mib: ((word >> 16) & 0xffff) as u16,
                timebase_hz: ((word >> 32) & 0xffff_ffff) as u32,
            }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DevEntryInfo {
        pub dev_class: u8,
        pub irq: u8,
        pub owner_ws: u8,
        pub version: u8,
        pub mmio_base: u32,
        pub mmio_size: u32,
        pub irq_count: u32,
    }

    impl DevEntryInfo {
        pub const fn pack_word0(self) -> u64 {
            (self.dev_class as u64)
                | ((self.irq as u64) << 8)
                | ((self.owner_ws as u64) << 16)
                | ((self.version as u64) << 24)
                | ((self.mmio_base as u64) << 32)
        }

        pub const fn pack_word1(self) -> u64 {
            (self.mmio_size as u64) | ((self.irq_count as u64) << 32)
        }

        pub const fn unpack(word0: u64, word1: u64) -> Self {
            Self {
                dev_class: (word0 & 0xff) as u8,
                irq: ((word0 >> 8) & 0xff) as u8,
                owner_ws: ((word0 >> 16) & 0xff) as u8,
                version: ((word0 >> 24) & 0xff) as u8,
                mmio_base: ((word0 >> 32) & 0xffff_ffff) as u32,
                mmio_size: (word1 & 0xffff_ffff) as u32,
                irq_count: ((word1 >> 32) & 0xffff_ffff) as u32,
            }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct WsDevAssign {
        pub fat_blk_idx: u8,
        pub cas_blk_idx: u8,
        pub net_idx: u8,
    }

    impl WsDevAssign {
        pub const NONE: Self = Self {
            fat_blk_idx: DEV_IDX_NONE,
            cas_blk_idx: DEV_IDX_NONE,
            net_idx: DEV_IDX_NONE,
        };

        pub const fn pack(self) -> u64 {
            (self.fat_blk_idx as u64)
                | ((self.cas_blk_idx as u64) << 8)
                | ((self.net_idx as u64) << 16)
        }

        pub const fn unpack(word: u64) -> Self {
            Self {
                fat_blk_idx: (word & 0xff) as u8,
                cas_blk_idx: ((word >> 8) & 0xff) as u8,
                net_idx: ((word >> 16) & 0xff) as u8,
            }
        }
    }
}

/// `WS_OP_CREATE` 的模式参数（传入 `arg0` / `a1`）：
/// - `0`（默认）：创建 32 MiB 完整交互式工作区（独立 `sos-kernel`、服务栈与 RAMDISK，对称无绑定 SMP 调度）；
/// - `1`（`--compute`）：创建 2 MiB 轻量无 MMIO 并行计算工作区（对称无绑定 SMP 并发执行）；
/// - `2`（检疫沙盒）：创建 64 MiB（32 MiB Guest RAM + 32 MiB 一次性 RAMDISK）零物理 MMIO、
///   HS 逃逸与通道双围栏隔离的检疫试跑工作区（仅允许与父工作区通过受限通道通信）。
pub const WS_CREATE_INTERACTIVE: usize = 0;
pub const WS_CREATE_COMPUTE: usize = 1;
pub const WS_CREATE_QUARANTINE: usize = 2;

/// Workspace 对外运行状态码（`WS_OP_STATUS` 返回值低 4 位 `val & 0x0F`）。
pub const WS_STATE_RUNNING: u32 = 0;
pub const WS_STATE_DEAD: u32 = 1;
pub const WS_STATE_DONE: u32 = 2;
pub const WS_STATE_FROZEN: u32 = 3;
/// `WS_OP_STATUS` 返回值中的后台守护标志位（bit 4，与低 4 位状态码及高 56 位 `region_start << 8` 正交）。
pub const WS_STATUS_FLAG_DAEMON: usize = 1 << 4;
/// `WS_OP_STATUS` 返回值中的交互工作区标志位（bit 5：1 = 交互式工作区，0 = 计算工作区）。
pub const WS_STATUS_FLAG_INTERACTIVE: usize = 1 << 5;
/// `WS_OP_STATUS` 返回值中的当前前台标志位（bit 6：1 = 当前独占前台控制台的工作区）。
pub const WS_STATUS_FLAG_FOREGROUND: usize = 1 << 6;
/// `WS_OP_STATUS` 返回值中的原生检疫沙盒标志位（bit 7：1 = 受 HS 逃逸/通道围栏约束的一次性检疫沙盒）。
pub const WS_STATUS_FLAG_QUARANTINE: usize = 1 << 7;

/// 进程死亡通知魔数（payload[0..4] LE）与原因偏移。
pub const MAGIC_DEATH: u32 = 0xF1B0_0001;
pub const DEATH_CAUSE_OFF: usize = 4;
/// 正常退出时的 u32 返回值，随同一条死亡通知交付。
pub const DEATH_STATUS_OFF: usize = 8;

/// 微内核缺页上调魔数（`"PFLT"`，payload[0..4] LE，sender 恒为 `0`）。
/// 布局：`[0..4]=MAGIC_PAGE_FAULT, [4..8]=fault_pid, [8..12]=scause, [12..16]=fault_tid, [16..24]=stval, [24..32]=sepc`。
pub const MAGIC_PAGE_FAULT: u32 = 0x5046_4C54;

/// 微内核前台 `Ctrl-C` (`0x03`) 中断通知魔数（`"INTR"`，payload[0..4] LE，sender 恒为 `0`）。
pub const MAGIC_INTERRUPT: u32 = 0x494E_5452;

/// 进程死亡原因。
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DeathCause {
    Exit = 0,
    Fault = 1,
}

/// 系统调用与服务公共结构化错误码。
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    Success = 0,
    InvalidPid = 1,
    QueueFull = 2,
    NoFreeSlot = 3,
    InvalidArg = 4,
    NotFound = 5,
    CapDenied = 6,
    CapExpired = 7,
    NoData = 8,
    NoSpace = 9,
    Io = 10,
    BrokenPipe = 11,
}

/// 解码同仓内核 ABI 的状态码。未知值表示 ABI 不一致。
pub fn error_from_code(v: usize) -> Error {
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
        10 => Error::Io,
        11 => Error::BrokenPipe,
        _ => panic!("unknown kernel error code"),
    }
}

/// 定长 40 字节 IPC 消息（内核填充 sender/recver）。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message {
    pub sender: u32,
    pub recver: u32,
    pub payload: [u8; 32],
}

impl Message {
    pub const fn new() -> Self {
        Self {
            sender: 0,
            recver: 0,
            payload: [0; 32],
        }
    }
}

impl Default for Message {
    fn default() -> Self {
        Self::new()
    }
}

const _: () = {
    assert!(core::mem::size_of::<Message>() == 40);
    assert!(core::mem::offset_of!(Message, sender) == 0);
    assert!(core::mem::offset_of!(Message, recver) == 4);
    assert!(core::mem::offset_of!(Message, payload) == 8);
    assert!(USER_STACK_TOP_VA % 4096 == 0);
    assert!(USER_STACK_ELASTIC_MIN_VA % 4096 == 0);
    assert!(USER_STACK_GUARD_VA % 4096 == 0);
    assert!(USER_STACK_TOP_VA - USER_STACK_ELASTIC_MIN_VA == 16 * 4096);
    assert!(USER_STACK_GUARD_VA + 4096 == USER_STACK_ELASTIC_MIN_VA);
    assert!(THREAD_STACK_ARENA_BASE_VA % (2 * 1024 * 1024) == 0);
    assert!(THREAD_STACK_SLOT_STRIDE == 16 * 4096);
    assert!(THREAD_STACK_ARENA_END_VA == 0x4150_0000);
    assert!(MAX_THREADS == 64 && MAX_THREADS_PER_PROC == 16 && MAX_CHILD_THREAD_SLOTS == 16);
    assert!(
        (WS_STATUS_FLAG_DAEMON
            | WS_STATUS_FLAG_INTERACTIVE
            | WS_STATUS_FLAG_FOREGROUND
            | WS_STATUS_FLAG_QUARANTINE)
            < (1 << 8)
    );
    assert!((WS_STATUS_FLAG_DAEMON & 0x0f) == 0);
    assert!((WS_STATUS_FLAG_INTERACTIVE & 0x0f) == 0);
    assert!((WS_STATUS_FLAG_FOREGROUND & 0x0f) == 0);
    assert!((WS_STATUS_FLAG_QUARANTINE & 0x0f) == 0);
    assert!((WS_STATUS_FLAG_DAEMON & WS_STATUS_FLAG_INTERACTIVE) == 0);
    assert!((WS_STATUS_FLAG_DAEMON & WS_STATUS_FLAG_FOREGROUND) == 0);
    assert!((WS_STATUS_FLAG_INTERACTIVE & WS_STATUS_FLAG_FOREGROUND) == 0);
    assert!((WS_STATUS_FLAG_QUARANTINE & (WS_STATUS_FLAG_DAEMON | WS_STATUS_FLAG_INTERACTIVE | WS_STATUS_FLAG_FOREGROUND)) == 0);
};

#[cfg(test)]
mod abi_tests {
    use super::*;

    #[test]
    fn elastic_stack_and_observability_abi_constants_match_contract() {
        assert_eq!(SYSCALL_FAULT_REPLY, 21);
        assert_eq!(SYSCALL_PROC_METRICS, 22);
        assert_eq!(SYSCALL_KLOG, 23);
        assert_eq!(SYSCALL_PROC_ATTENTION, 24);
        assert_eq!(SYSCALL_PIPE, 25);
        assert_eq!(SYSCALL_IRQ, 26);
        assert_eq!(SYSCALL_THREAD, 27);
        assert_eq!(SYSCALL_FUTEX, 28);
        assert_eq!(THREAD_OP_SPAWN, 1);
        assert_eq!(THREAD_OP_EXIT, 2);
        assert_eq!(THREAD_OP_JOIN, 3);
        assert_eq!(THREAD_OP_SELF, 4);
        assert_eq!(THREAD_OP_CTL, 5);
        assert_eq!(THREAD_OP_IPC_TRY_RECV, 6);
        assert_eq!(FUTEX_OP_WAIT, 1);
        assert_eq!(FUTEX_OP_WAKE, 2);
        assert_eq!(FUTEX_OP_REQUEUE, 3);
        assert_eq!(IRQ_OP_BIND, 1);
        assert_eq!(IRQ_OP_WAIT, 2);
        assert_eq!(IRQ_OP_ACK, 3);
        assert_eq!(MAX_IRQS, 64);
        assert_eq!(MAX_PROCS, 32);
        assert_eq!(MAX_THREADS, 64);
        assert_eq!(MAX_THREADS_PER_PROC, 16);
        assert_eq!(MAX_PIPES, 8);
        assert_eq!(PIPE_BUF_SIZE, 4096);
        assert_eq!(PIPE_OP_CREATE, 1);
        assert_eq!(PIPE_OP_READ, 2);
        assert_eq!(PIPE_OP_WRITE, 3);
        assert_eq!(PIPE_OP_CLOSE, 4);
        assert_eq!(PIPE_END_READ, 0);
        assert_eq!(PIPE_END_WRITE, 1);
        assert_eq!(WEIGHT_PROC_FG, 400);
        assert_eq!(WEIGHT_PROC_NORMAL, 100);
        assert_eq!(WEIGHT_PROC_BG, 50);
        assert_eq!(error_from_code(Error::BrokenPipe as usize), Error::BrokenPipe);
        assert_eq!(FAULT_ACTION_RESUME, 0);
        assert_eq!(FAULT_ACTION_KILL, 1);
        assert_eq!(MAGIC_PAGE_FAULT, u32::from_be_bytes(*b"PFLT"));
        assert_eq!(MAGIC_INTERRUPT, u32::from_be_bytes(*b"INTR"));
        assert_eq!(USER_STACK_TOP_VA, 0x4030_0000);
        assert_eq!(USER_STACK_ELASTIC_MIN_VA, 0x402F_0000);
        assert_eq!(USER_STACK_GUARD_VA, 0x402E_F000);
        assert_eq!(USER_STACK_TOP_VA - USER_STACK_ELASTIC_MIN_VA, 64 * 1024);
        assert_eq!(USER_STACK_ELASTIC_MIN_VA - USER_STACK_GUARD_VA, 4096);

        // ADR-T10 thread tref, ThreadInfoSnap, IsaTag & child stack arena checks.
        let tref = pack_tref(17, 0x42A5);
        assert_eq!(unpack_tref(tref), (17, 0x42A5));
        let tsnap = ThreadInfoSnap {
            tid: 17,
            pid: 11,
            state: 2,
            isa_tag: ISA_TAG_RV64V,
            eff_weight: 400,
            tid_gen: 7,
        };
        assert_eq!(ThreadInfoSnap::unpack(tsnap.pack()), tsnap);
        assert_eq!(isa_tag_label(ISA_TAG_RV64GC), "rv64gc");
        assert_eq!(isa_tag_label(ISA_TAG_RV64V), "rv64v");
        assert_eq!(isa_tag_label(ISA_TAG_WASM32), "wasm32");
        assert_eq!(isa_tag_label(ISA_TAG_ACCEL), "accel");
        assert_eq!(thread_stack_slot_of_va(0x413F_FFFF), None);
        assert_eq!(thread_stack_slot_of_va(0x4150_0000), None);
        assert_eq!(thread_stack_slot_of_va(0x4140_0000), Some((0, true)));
        assert_eq!(thread_stack_slot_of_va(0x4140_0FFC), Some((0, true)));
        assert_eq!(thread_stack_slot_of_va(0x4140_1000), Some((0, false)));
        assert_eq!(thread_stack_slot_of_va(0x414F_F000), Some((15, false)));
        assert_eq!(thread_stack_top_va(0), 0x4141_0000);
        assert_eq!(thread_stack_elastic_min_va(0), 0x4140_1000);
        assert_eq!(thread_stack_guard_va(15), 0x414F_0000);

        assert_eq!(WS_CREATE_INTERACTIVE, 0);
        assert_eq!(WS_CREATE_COMPUTE, 1);
        assert_eq!(WS_CREATE_QUARANTINE, 2);
        assert_eq!(WS_OP_FG_EPOCH, 16);
        assert_eq!(WS_OP_VCON_DUMP, 17);
        assert_eq!(WS_OP_TAKE_INTR, 18);
        assert_eq!(WS_OP_KLOG_WRITE, 19);
        assert_eq!(WS_OP_KLOG_DUMP, 20);
        assert_eq!(WS_OP_SET_NAME, 21);
        assert_eq!(WS_OP_GET_NAME, 22);
        assert_eq!(WS_OP_SET_WEIGHT, 23);
        assert_eq!(WS_OP_SCHED_INFO, 24);
        assert_eq!(WS_OP_GPA_TO_HPA, 25);
        assert_eq!(WS_OP_DEV_INFO, 26);
        assert_eq!(WS_OP_IRQ_CONSUME, 27);
        assert_eq!(WS_OP_IRQ_ACK, 28);
        assert_eq!(WS_DESTROY_POWEROFF_ALL, 0x5057_4F46);
        assert_eq!(WS_SELF_FLAG_FOREGROUND, 1 << 8);
        assert_eq!(WS_SELF_FLAG_POWEROFF, 1 << 9);

        let sum = dev_info::DevSummary {
            dev_count: 7,
            cpu_count: 4,
            via_dtb: true,
            ram_mib: 512,
            timebase_hz: 10_000_000,
        };
        assert_eq!(dev_info::DevSummary::unpack(sum.pack()), sum);
        let dev = dev_info::DevEntryInfo {
            dev_class: dev_info::DEV_CLASS_VIRTIO_NET,
            irq: 8,
            owner_ws: 0,
            version: 1,
            mmio_base: 0x1000_8000,
            mmio_size: 0x1000,
            irq_count: 42,
        };
        assert_eq!(
            dev_info::DevEntryInfo::unpack(dev.pack_word0(), dev.pack_word1()),
            dev
        );
        let assign = dev_info::WsDevAssign {
            fat_blk_idx: 2,
            cas_blk_idx: 3,
            net_idx: 6,
        };
        assert_eq!(dev_info::WsDevAssign::unpack(assign.pack()), assign);
        assert_eq!(SERVICE_PID_MAX, 8);
        assert_eq!(FIRST_NON_SERVICE_PID, 9);
        assert!(core::mem::size_of::<boot_bundle::BootBundleHeader>() <= 4096);
        assert_eq!(WS_STATUS_FLAG_DAEMON, 1 << 4);
        assert_eq!(WS_STATUS_FLAG_INTERACTIVE, 1 << 5);
        assert_eq!(WS_STATUS_FLAG_FOREGROUND, 1 << 6);
        assert_eq!(WS_STATUS_FLAG_QUARANTINE, 1 << 7);
    }
}
