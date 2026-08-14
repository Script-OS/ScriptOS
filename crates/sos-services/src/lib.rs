//! `sos-services` —— 系统服务栈支持库（Task D1，D33）。
//!
//! 本 crate 的 bin（service-pm / client-test）是 **VU 用户态进程**：每进程
//! 独立 Sv39 根（E5）、统一链接 VA 0x40000000、镜像由 QEMU loader 装配期
//! 装入（D29 同机制）。所有能力经 `shared/` 契约（D31）的 VU ecall 进入
//! sos-kernel，本 crate **不含任何内核实现**（调度、页表、队列都在内核）。
//!
//! 模块：
//! - [`syscall`]：VU ecall 封装（print/yield/ipc_send/ipc_recv/process_create/
//!   map_block/unmap_block/process_exit，编号见 shared/）。
//! - [`console`]：经 print syscall 的输出（putstr/putdec/puthex）。
//! - [`protocol`]：service-pm 请求/回复 Message.payload 布局（P1 汇编客户端
//!   按同布局硬编码，见 sos-kernel/src/p1.S 注释互指）。

#![no_std]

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
    /// 命令 2：客户端校验完成（service-pm 打印 D1 OK 后 process_exit）。
    pub const CMD_DONE: u8 = 2;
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
///   store 属 POC 内部信任，CAP 权限管控归 Task G）。回复 [4..8]=Error。
pub mod mm_protocol {
    pub const CMD_ALLOC: u8 = 1;
    pub const CMD_FREE: u8 = 2;
    /// E6 场景填充命令（服务只记日志不回复，避免回复淹没客户端队列）。
    pub const CMD_PING: u8 = 3;
    /// E2b 共享映射命令（HPA → 请求方进程自身 VA）。
    pub const CMD_MAP: u8 = 4;
    /// 区块映射到请求方进程的目标 VA（D34 场景固定）。
    pub const BLOCK_VA: usize = 0x5000_0000;
    /// perm R|W（bit0=R、bit1=W；无 X——数据区块）。
    pub const PERM_RW: usize = 0x3;
    /// perm R（E2b 共享读：store 只读客户端区块）。
    pub const PERM_R: usize = 0x1;
}

/// service-ipc-reg 协议（Task D2，D34；P1 汇编客户端互指）。
///
/// - register：请求 payload[0]=1、[4..8]=名字 u32 LE（4 字节标签）、
///   [8..12]=pid u32 LE。回复 [4..8]=Error。
/// - lookup：请求 payload[0]=2、[4..8]=名字 u32 LE。
///   回复 [4..8]=Error（未注册 = NotFound）、[8..16]=pid u64 LE（命中时）。
/// - done：请求 payload[0]=3（客户端 D2 校验完成：服务打印 D2 OK 后
///   process_exit，内核终局 SRST shutdown）。
pub mod reg_protocol {
    pub const CMD_REGISTER: u8 = 1;
    pub const CMD_LOOKUP: u8 = 2;
    pub const CMD_DONE: u8 = 3;
    /// D2 场景注册的名字标签（"PM  " 的 u32 LE）。
    pub const NAME_PM: u32 = 0x2020_4D50;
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
/// - done（=6）：客户端 E2b 校验完成：服务端释放存储区块（unmap + MM free）
///   后打印 final stats 与 E2b terminal 行，再向 IPC-REG 发 bye 并
///   process_exit（IPC-REG 收到 bye 后退出 → 内核终局 SRST shutdown，D36）。
///   服务端不退出前的回复：先回 ack（命令回显 + Success），客户端凭 ack 退出。
///
/// 回复（全部命令，payload）：[0]=命令回显、[4..8]=错误码 u32 LE、
/// [8..16]=值 0 u64 LE、[16..24]=值 1 u64 LE（commit：块数/去重块数；
/// checkout：内容长度；history：条目数；branch/done：0）。
///
/// 错误码（payload[4..8]，服务级命名空间；与 shared::Error 的 syscall 层
/// 错误码独立）：0=Success、1=RevisionNotFound、2=BranchNotFound、
/// 3=BranchExists、4=BranchTipEmpty、5=ObjectNotFound、6=HashMismatch、
/// 7=MalformedObject、8=Backend、9=InvalidArg（参数非法/区块不可映射/
/// 内容超区块上限）。
pub mod store_protocol {
    pub const CMD_GO: u8 = 1;
    pub const CMD_COMMIT: u8 = 2;
    pub const CMD_CHECKOUT: u8 = 3;
    pub const CMD_BRANCH: u8 = 4;
    pub const CMD_HISTORY: u8 = 5;
    pub const CMD_DONE: u8 = 6;
    /// 分支动作：1=create、2=switch。
    pub const BRANCH_CREATE: u32 = 1;
    pub const BRANCH_SWITCH: u32 = 2;
    /// P1 → client-store 的启动信号魔数（payload[0..4]）。
    pub const MAGIC_GO: u32 = 0xE2B0_0001;
    /// service-store 的 well-known 槽（slot 6 = pid 6；P2/P3 占 slot 4/5，
    /// 内核进程表 8 槽 0-7——E2b 规格的「pid 4/5」与槽位事实冲突，以本常量为准）。
    pub const ST_PID: usize = 6;
    /// client-store 的 well-known 槽（slot 7 = pid 7）。
    pub const CS_PID: usize = 7;
    /// service-store 镜像 HPA（QEMU loader 装入；IPC-REG 经 process_create 创建）。
    pub const STORE_HPA: usize = 0x8620_0000;
    /// client-store 镜像 HPA。
    pub const CLIENT_HPA: usize = 0x8640_0000;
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
}

/// VU ecall 封装（编号/语义见 shared/ 契约；内核在 sepc+4 后恢复）。
pub mod syscall {
    use core::arch::asm;
    use shared::{Error, Message, SYSCALL_IPC_RECV, SYSCALL_IPC_SEND, SYSCALL_PROCESS_CREATE, SYSCALL_PROCESS_EXIT, SYSCALL_PRINT, SYSCALL_YIELD};

    /// 从内核返回的 usize 重建 Error（Error 为 repr(u32)，内核写入 a0 即其值）。
    fn err_of(v: usize) -> Error {
        match v {
            0 => Error::Success,
            1 => Error::InvalidPid,
            2 => Error::QueueFull,
            3 => Error::NoFreeSlot,
            4 => Error::InvalidArg,
            _ => Error::NotFound,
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
                options(nostack, preserves_flags)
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
                options(nostack, preserves_flags)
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
                options(nostack, preserves_flags)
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
                options(nostack, preserves_flags)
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
                options(nostack, preserves_flags)
            );
        }
        (err_of(err), pid)
    }

    /// 区块映射（SYSCALL_MAP_BLOCK）：a0=pid、a1=VA、a2=HPA、a3=perm。
    #[inline]
    pub fn map_block(pid: usize, va: usize, hpa: usize, perm: usize) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") pid => err,
                in("a1") va,
                in("a2") hpa,
                in("a3") perm,
                in("a7") shared::SYSCALL_MAP_BLOCK,
                options(nostack, preserves_flags)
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
                options(nostack, preserves_flags)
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
}

/// 经 print syscall 的输出。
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
            putchar(if nibble < 10 { b'0' + nibble } else { b'a' + nibble - 10 });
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

/// 简易 bump 分配器（Task E2b，D36）：service-store 需要堆（lore-store 的
/// Repo/Vec/String 走 alloc），而 sos-services 保持 0 外部依赖——自研最小
/// bump（只分配不释放）覆盖 POC 场景。
///
/// 容量论证（E2b 场景，256KiB 内容）：检出物化 3 次 × 256KiB = 768KiB
/// （bump 不回收，峰值即累计）+ 提交瞬态（manifest/commit 对象 <64KiB）
/// → 1MiB 堆充足。**不得**在其它 bin 声明 `#[global_allocator]`（它们不
/// 分配，声明只会把 1MiB 塞进各自 .bss）。
///
/// 语义与界限：单 hart 顺序执行、无锁；分配只前进（leak 语义——内容寻址
/// 对象本身存于 MM 区块不进堆，堆只承载元数据与瞬态缓冲，与「POC RAM
/// 易失」一致）；对齐 16；容量耗尽 → 返回 null（alloc 失败语义，调用方
/// 按 OOM 处理——本场景容量论证下不可达，防御性诊断）。
pub mod bump {
    use core::alloc::{GlobalAlloc, Layout};
    use core::cell::UnsafeCell;
    use core::ptr;

    /// 堆区大小（1MiB，见模块头容量论证）。
    pub const HEAP_SIZE: usize = 1024 * 1024;

    struct Heap(UnsafeCell<[u8; HEAP_SIZE]>);
    /// SAFETY：非 pub、单 hart 顺序执行（VU 进程无并发路径）。
    unsafe impl Sync for Heap {}

    static HEAP: Heap = Heap(UnsafeCell::new([0; HEAP_SIZE]));

    /// bump 分配器实例（bin 内以 `#[global_allocator]` 声明）。
    pub struct BumpAllocator {
        next: UnsafeCell<usize>,
    }
    /// SAFETY：非 pub、单 hart 顺序执行。
    unsafe impl Sync for BumpAllocator {}

    impl BumpAllocator {
        pub const fn new() -> Self {
            BumpAllocator {
                next: UnsafeCell::new(0),
            }
        }
    }

    unsafe impl GlobalAlloc for BumpAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let base = HEAP.0.get() as usize;
            let next = self.next.get();
            // SAFETY：单 hart 顺序执行（见 BumpAllocator 注释）。
            let cur = unsafe { *next };
            let aligned = (cur + layout.align() - 1) & !(layout.align() - 1);
            if aligned + layout.size() > HEAP_SIZE {
                // OOM：本场景容量论证下不可达；返回 null（alloc 失败语义）。
                return ptr::null_mut();
            }
            unsafe { *next = aligned + layout.size() };
            (base + aligned) as *mut u8
        }

        unsafe fn dealloc(&self, _ptr: *mut u8, _layout: Layout) {
            // bump 语义：不释放（leak；见模块头）。
        }
    }
}
