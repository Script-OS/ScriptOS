//! service-shell —— 交互 shell 服务（Task J，well-known pid 10，D49）。
//!
//! VU 用户态进程：独立 Sv39 根（E5）；**映像位于共享包 cache 区**
//! （HPA 0x89600000 = 0x89000000 + 0x600000，QEMU loader 装配期装入，
//! run.sh），pm 经 process_create(源=cache 区 HPA) 运行期创建——与
//! service-exec 同模式（D46/D49）。
//!
//! 进程形态约束（cache 区 G 阶段只读、VS 段 R|X）：
//! - 映像区（VA 0x40000000..0x40200000）**零写入**——本进程零可变 static
//!   （.bss/.data 为空；shell_entry.S 不清 bss、栈不进映像）；
//! - 可写状态 = MM 区块（VA 0x40400000..0x40600000，pm 经 map_block 映射）：
//!   行缓冲 0x40404000..0x40404100（256B）、消息缓冲 0x40404104 起、
//!   cwd 缓冲 0x40404164 起；**栈 0x40408000..0x4040C000（16KiB，向下
//!   生长）——FS-1 栈搬迁**（旧栈区 [0x40400000,0x40404000) 与 vfs 协议
//!   store-IO 独占区重叠，见 shell_entry.S 头注释与 shell_protocol）。
//!
//! 行为（D49）：读行循环——getchar syscall 11 轮询（非阻塞：NoData →
//! yield，输入缓冲在本进程，内核不缓存）+ echo + backspace（0x7f/0x08，
//! 回显 "\x08 \x08"）；**Task M2（D52）**：NORMAL 下非内建命令（cd/exit/
//! help 除外）一律 /bin/<cmd> PATH 查找（vfs STAT）→ pm CMD_EXEC →
//! 前台等待；VERIFY 的 J 相位内建命令保留原样（help/echo/run/ps/cat/
//! snapshot/rollback/caps/blktest/ls/cd/mkdir/write/rm——`if quiet()`
//! 分流，B1–J 判定逐字不回归）；**前台独占控制台**（exec/run 后
//! ipc_send 存活探针等 app 死亡才继续读输入）；
//! **FS-1**：文件命令（ls/cd/cat/mkdir/write/rm）与 snapshot/rollback 经
//! **vfs IPC + 共享块数据面**（本进程可写状态块 = 客户端区块：path @
//! PATH_OFF、内容/ls 结果 @ DATA_OFF；vfs 动态 pid 由 GO 消息携带——
//! VERIFY = 首个空闲槽 5、NORMAL = slot 13）；cwd = 本进程状态（相对路径
//! 拼接为绝对后发给 vfs）；结构化错误（ENOENT/EISDIR/…）可见打印，vfs
//! 缺席不静默降级；exit 走 pm 退出协议（exit_request → 批准 → 内核 exit）。
//!
//! **M3+N2+N3（2026-08-16）**：NORMAL 提示符带 cwd（`sos:/>`/`sos:/tmp>`
//! ——prompt() 拼接 cwd 状态；VERIFY 的 `sos> ` 逐字不变）；NORMAL help
//! 分组（文件/系统/内建/ScriptOS 特性；VERIFY help 行逐字不变）；boot
//! banner 一行（GO 后仅 NORMAL 打印，lib.rs demo_protocol::BANNER）；
//! about/feat/demo 内建（demo 编排前台故事线——每 demo 全部经真实协议：
//! snapshot 经 vfs/store 往返 + 复原字节比对、caps 经 pm cap 命令组
//! revoke→真实 vfs CapDenied→regrant、crash/blk 经 /bin exec 链、wasm
//! 说明性降级 + ps 现状证据、net 经 pm CMD_NET_DEMO 按需路径、ws 经
//! /bin/ws exec 链；禁止硬编码输出、错误路径不吞）。
//! **W2（2026-08-16）**：NORMAL 提示符加 workspace 身份前缀 `[A]`/`[B]`
//! （GO 时 syscall 12 op 6 查询自身 ws id——0='A'/非 0='B'；标签存
//! WS_TAG_FIELD，prompt() 拼接；VERIFY 提示符逐字不变）。B workspace 的
//! shell 走同一 quiet 路径（B-clone 模式字节 'N'）→ 提示符 `[B]sos:/>`；
//! 首次 op 6 = B 静默 boot 完成信号（hivebase VERIFY SRST 收口相位消费）。
//! **W2-FIX（2026-08-17）**：读行循环空闲段（getchar NoData 路径）在
//! NORMAL（'D'/'N'）下每 512 次 NoData 重查一次 op 6 的 fg 位——false→
//! true 跳变（本 workspace 刚成为前台）= 立即重印提示符（用户实测
//! 「switch 后提示符不出现、需回车一次」的修复；VERIFY 零改动）。
//!
//! J4（D50）能力操作：blktest 块设备往返（数据面 = 内核 map_block 共享
//! 映射经 blk 搬运，禁止 IPC 消息流冒充）+ 越界块号结构化负向 + size
//! 几何行；caps 经 pm cap_query（FS-1 起查四位：STORE_READ/IPC_USE/
//! FS_READ/FS_WRITE——FS 权限授权如实展示）。GO 消息携带本进程块 HPA
//! （payload[4..12]）与 vfs 动态 pid（payload[12..16]）。

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::panic::PanicInfo;

global_asm!(include_str!("../../shell_entry.S"));

use shared::{Error, Message, WS_OP_SELF};
use sos_services::bin_protocol::{BIN_APPS, CMD_EXEC};
use sos_services::blk_protocol::{
    BLK_PID, BLOCK_COUNT, BLOCK_SIZE, CMD_READ, CMD_SIZE, CMD_WRITE, ERR_INVALID_ARG,
    ERR_OUT_OF_RANGE, ERR_SUCCESS,
};
use sos_services::cap_protocol::{
    CAP_FS_READ, CAP_FS_WRITE, CAP_IPC_USE, CAP_STORE_READ, CMD_CAP_GRANT, CMD_CAP_QUERY,
    CMD_CAP_REVOKE,
};
use sos_services::clean;
use sos_services::console::{putdec, puthex, putstr};
use sos_services::demo_protocol::{BANNER, CMD_NET_DEMO, DEMO_FS_REGRANT_TICKS};
use sos_services::pm_protocol::PM_PID;
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::quiet;
use sos_services::shell_protocol::{
    APP_CRASH, APP_ECHO, APP_HELLO, CMD_PS, CMD_RUN, J_GO_MAGIC, SHELL_ARGV_MAX, SHELL_ARGV_OFF,
    SHELL_PID,
};
use sos_services::syscall;
use sos_services::vfs_protocol::{
    CMD_LS, CMD_MKDIR, CMD_READ as VFS_CMD_READ, CMD_RM, CMD_ROLLBACK, CMD_SNAPSHOT, CMD_STAT,
    CMD_WRITE as VFS_CMD_WRITE, DATA_OFF, ERR_CAP_DENIED, ERR_EXISTS, ERR_ISDIR, ERR_NAMETOOLONG,
    ERR_NOENT, ERR_NOSPC, ERR_NOTDIR, ERR_ROFS, ERR_STORE, PATH_OFF,
};

// ---- 可写状态块布局（VM 区块 0x40400000，R|W；映像区零写入）----
/// 读行缓冲（256B，含 NUL 终止）。
const LINE_BASE: usize = 0x4040_4000;
/// 行缓冲容量（含 NUL）。
const LINE_CAP: usize = 256;
/// 当前行长（u32 LE；紧随行缓冲之后）。
const LEN_PTR: usize = 0x4040_4100;
/// send 消息缓冲（Message = 40B）。
const SEND_MSG: usize = 0x4040_4104;
/// recv 消息缓冲（Message = 40B）。
const RECV_MSG: usize = 0x4040_412C;
/// 本进程可写状态块 HPA（u64 LE；pm 在 GO 消息 payload[4..12] 携带，
/// GO 等待时写入本字段——blktest 与 vfs 数据面的共享块参数）。
const SHELL_BLK_HPA: usize = 0x4040_4154;
/// blktest 数据缓冲 VA（u64 LE；GO 时写入本字段 = 0x40410000：可写块内
/// offset 0x10000 的真实 VA（块 VA 基址 0x40400000 + 0x10000），与 blk
/// 载荷 offset 契约（BLK_BUF_OFF）几何一致。运行时经 read_volatile 载入
/// （跨 ecall 纪律 + 布局隔离纵深，见 blktest_cmd 注释）。
const SHELL_BUF_VA: usize = 0x4040_415C;
/// FS-1（D51）：vfs 动态 pid（u32 LE；pm 在 GO 消息 payload[12..16] 携带
/// ——VERIFY = 首个空闲槽 5、NORMAL = slot 13）。0 = 未携带（vfs 缺席，
/// 文件命令结构化报错，不静默降级）。
const VFS_PID_FIELD: usize = 0x4040_4164;
/// FS-1（D51）：cwd 字符串缓冲（256B，绝对路径，无 NUL 终止）。
const CWD_BASE: usize = 0x4040_4168;
/// cwd 长度（u32 LE @ CWD_BASE + 256）。
const CWD_LEN: usize = 0x4040_4268;
/// W2：workspace 身份标签字节（'A'/'B'；GO 时经 syscall 12 op 6 查询自身
/// ws id 写入——0 → 'A'，非 0 → 'B'；查询失败防御默认 'A'）。提示符
/// [A]/[B] 前缀的身份来源（VERIFY 的 `sos> ` 路径不读本字段）。
const WS_TAG_FIELD: usize = 0x4040_426C;
/// blktest 数据缓冲 VA 值（块内 offset 0x10000；GO 时存入 SHELL_BUF_VA）。
const BLK_BUF_VA: usize = 0x4041_0000;
/// blktest 缓冲在块内的 offset。
const BLK_BUF_OFF: u32 = 0x10000;
/// blktest 的块号（42——POC 任意块号；往返校验的真实块号寻址证据）。
const BLK_TEST_BLOCK: u64 = 42;
/// FS-1（D51）：path 写入客户端区块的 offset（vfs 协议 PATH_OFF；VA =
/// 0x40414000——本进程可写状态块内）。
const PATH_VA: usize = 0x4040_0000 + PATH_OFF;
/// FS-1（D51）：内容/ls 结果数据面 offset（vfs 协议 DATA_OFF；VA =
/// 0x40418000）。
const DATA_VA: usize = 0x4040_0000 + DATA_OFF;
/// FS-1（D51）：path 上限（vfs split_path 同值 128）。
const PATH_MAX: usize = 128;
/// Task M1（D52）：argv 字节区 VA（本进程可写块内 offset SHELL_ARGV_OFF =
/// 0x1C000——FS-1 布局空闲区；`run <app> <args...>` 的 argv 源，经共享块
/// 数据面由 pm 读取：shell 块 → pm → app 块，禁止 IPC 消息流冒充）。
const ARGV_VA: usize = 0x4040_0000 + SHELL_ARGV_OFF;

/// 服务入口（shell_entry.S 设置栈后调用；不返回）。
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] service-shell: boot at VA 0x40000000 (pid 10, well-known shell; image from package cache 0x89600000 R|X, writable state at 0x40400000, D49)\n");
    }

    // 等 pm 的 GO（创建 + 可写块映射后发送；GO 到达即映射已就位）。
    // payload 经 volatile 读取：内核在 ecall 期间写入 recv 缓冲，编译器对
    // 跨 ecall 的普通载荷读存在 layout 敏感的 O2 误调度（见 service_pm
    // payload_u32 注释——Task I 实测同病类），volatile 强制真实加载。
    let mut msg = Message::new();
    loop {
        let err = syscall::ipc_recv(&mut msg);
        let magic = unsafe { core::ptr::read_volatile(msg.payload.as_ptr() as *const u32) };
        if err == Error::Success && magic == J_GO_MAGIC {
            break;
        }
    }
    // J4（D50）：GO 携带本进程可写状态块 HPA（blktest 共享块数据面参数）。
    let hpa = u64::from_le_bytes([
        unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(4)) },
        unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(5)) },
        unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(6)) },
        unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(7)) },
        unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(8)) },
        unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(9)) },
        unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(10)) },
        unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(11)) },
    ]);
    // SAFETY：SHELL_BLK_HPA 在可写区块内；本进程唯一写入者。
    unsafe { core::ptr::write_volatile(SHELL_BLK_HPA as *mut u64, hpa) };
    // FS-1（D51）：GO 携带 vfs 动态 pid（payload[12..16] u32 LE）——
    // VERIFY = 首个空闲槽 5、NORMAL = slot 13；文件命令经本字段确定请求
    // 目标（0 = vfs 缺席 → 结构化报错，不静默降级）。
    let vfs_pid = u32::from_le_bytes([
        unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(12)) },
        unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(13)) },
        unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(14)) },
        unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(15)) },
    ]);
    unsafe { core::ptr::write_volatile(VFS_PID_FIELD as *mut u32, vfs_pid) };
    // cwd 初始 = "/"。
    unsafe { core::ptr::write_volatile(CWD_BASE as *mut u8, b'/') };
    unsafe { core::ptr::write_volatile(CWD_LEN as *mut u32, 1) };
    // J4（D50）：blktest 缓冲 VA 亦存入可写块（运行时加载，见 SHELL_BUF_VA
    // 注释：跨 ecall 纪律 + 布局隔离纵深）。
    unsafe { core::ptr::write_volatile(SHELL_BUF_VA as *mut u64, BLK_BUF_VA as u64) };
    // **W2（2026-08-16）**：workspace 身份查询——syscall 12 op 6（自身
    // ws id + 是否前台）。提示符 [A]/[B] 标签的身份来源（0 → 'A'，
    // 非 0 → 'B'；查询失败防御默认 'A'——错误路径不吞没但提示符不因
    // 身份查询失败而失去可用性）。HS 侧副作用（非本进程语义）：非 0 ws
    // 的首次查询 = B 静默 boot 完成信号（VERIFY SRST 收口）；ws 0 在
    // NORMAL 下触发 B workspace 创建（见 hivebase workspace.rs）。
    let (err, data) = syscall::workspace(WS_OP_SELF as usize, 0, 0);
    let tag: u8 = if err == Error::Success {
        if (data & 0xff) == 0 {
            b'A'
        } else {
            b'B'
        }
    } else {
        b'A'
    };
    // SAFETY：WS_TAG_FIELD 在可写状态块内；本进程唯一写入者。
    unsafe { core::ptr::write_volatile(WS_TAG_FIELD as *mut u8, tag) };
    // **W2-FIX（2026-08-17）**：boot 期 op 6 的 fg 位（data>>8 & 1）= 本
    // workspace 的初始前台状态（A = 前台、B = 后台——B 在 A 的 op 6 之后
    // 相位错开 boot）——空闲段跳变检测的基线；查询失败防御取 false
    // （B 侧语义自洽——后台基线；A 侧查询失败时首个查询周期会按
    // false→true 补印一次提示符，无冻结风险）。
    let was_foreground_init = err == Error::Success && ((data >> 8) & 1) == 1;
    // **Task N2（2026-08-16）**：NORMAL boot banner（版本 + 运行模式 +
    // 特性提示，一行）。仅 NORMAL 打印——VERIFY 的 shell 行为逐字不变
    // （B1–J 判定零漂移）。
    if quiet() {
        putstr(BANNER);
        putstr("\n");
    }
    if !quiet() {
        putstr("[sos-services] service-shell: go received — read-line loop (getchar syscall 11 non-blocking poll + yield; commands: help/echo/run/ps/ls/cd/cat/mkdir/write/rm/snapshot/rollback/caps/blktest/exit)\n");
    }

    line_reset();
    prompt();
    // **W2-FIX（2026-08-17，用户实测缺陷 3）**：前台跳变检测状态——boot 期
    // op 6 的 fg 位为基线；空闲段（getchar NoData 路径）每 512 次轮询重查
    // 一次 op 6（成本可忽略——本循环自身每秒数千次 NoData），false→true
    // 跳变（本 workspace 刚成为前台）→ 立即重印提示符（含正确 [A]/[B]
    // 前缀与 cwd）——用户实测「ws switch 1 后 [B]sos 不出现、需回车一次」
    // 的修复。VERIFY（quiet()=false）零改动（VERIFY 不跑 switch）。
    let mut idle_polls: usize = 0;
    let mut was_foreground = was_foreground_init;
    loop {
        let (err, ch) = syscall::getchar();
        if err == Error::NoData {
            // 非阻塞语义：无输入 → yield，输入缓冲在本进程（内核不缓存）。
            // W2-FIX：NORMAL 下每 512 次 NoData 查一次自身是否前台（op 6
            // 既有语义不变——HS 侧诊断行已 per-ws-id 一次性门控，见
            // hivebase workspace.rs ws_self）；检测到 false→true 跳变 =
            // 本 workspace 刚被 switch 为前台 → 立即重印提示符。
            if quiet() {
                idle_polls += 1;
                if idle_polls >= 512 {
                    idle_polls = 0;
                    let (serr, sdata) = syscall::workspace(WS_OP_SELF as usize, 0, 0);
                    if serr == Error::Success {
                        let fg = ((sdata >> 8) & 1) == 1;
                        if fg && !was_foreground {
                            prompt();
                        }
                        was_foreground = fg;
                    }
                }
            }
            syscall::yield_now();
            continue;
        }
        if err != Error::Success {
            continue;
        }
        match ch {
            b'\r' | b'\n' => {
                putstr("\n");
                execute_line();
                line_reset();
                prompt();
            }
            0x7f | 0x08 => {
                // backspace：删末字符 + 终端惯例回显（\b 空格 \b）。
                let n = line_len();
                if n > 0 {
                    set_len(n - 1);
                    putstr("\x08 \x08");
                }
            }
            c if c >= 0x20 && c < 0x7f => {
                // 可打印字符：入缓冲 + echo（回显 = 输入链可见证据）。
                let n = line_len();
                if n < LINE_CAP - 1 {
                    // SAFETY：单 hart 顺序执行；行缓冲在可写区块内。
                    // write_volatile：与 line_len 的 read_volatile 配对——
                    // 跨 ecall 的普通读/写存在 layout 敏感的 O2 误调度
                    // （riscv64 后端，本仓库 Task I 实测同病类），行缓冲与
                    // 长度是本进程与内核输入链之间的共享面，全部 volatile。
                    unsafe { core::ptr::write_volatile((LINE_BASE + n) as *mut u8, c) };
                    set_len(n + 1);
                    syscall::putchar(c);
                }
            }
            _ => {
                // 其余控制字符（\t 等）忽略——POC 最小行编辑面。
            }
        }
    }
}

/// 执行一行命令：先经 read_volatile 把行缓冲拷贝到栈上局部数组（行长
/// 钳制 LINE_CAP），再在局部数组上拆首 token = 命令、其余（去前导空格）
/// = 参数并分发。
///
/// 结构（2026-08-15 O2 误编译实证）：原实现 = tokenize 直接对行缓冲
/// 切片扫描（from_raw_parts(LINE_BASE, n) + 索引循环）。该形态在 O2 下
/// 产生 layout 敏感的误编译——实测行缓冲内容与长度字段均正确（内核
/// 陷阱内转储实证 7 = "echo hi"），但本函数读到的行长变成 0x1FC000
/// （2MiB − 16KiB），put_arg 以巨大长度走查整个区块直到 0x40600000
/// 页错误死亡（fatal scause=13 stval=0x40600000 实证；O1 构建与加调试
/// 行均不触发——layout 敏感）。加固：行长钳制 LINE_CAP（真实不变量：
/// 缓冲 256B，超长读取本身越界）+ 全部经 read_volatile 拷贝到栈上
/// 局部数组后扫描（volatile 语义消除跨 ecall 缓存误调度；局部数组无
/// 指针来源问题）。语义与加固前一致（行长 ≤ 255 的正常路径逐字节等价）。
fn execute_line() {
    let n = line_len().min(LINE_CAP);
    let mut buf = [0u8; LINE_CAP];
    // SAFETY：行缓冲在可写区块内；n 已钳制 ≤ LINE_CAP。
    for i in 0..n {
        buf[i] = unsafe { core::ptr::read_volatile((LINE_BASE + i) as *const u8) };
    }
    let buf = &buf[..n];
    let mut i = 0usize;
    while i < n && buf[i] == b' ' {
        i += 1;
    }
    let cmd_start = i;
    while i < n && buf[i] != b' ' {
        i += 1;
    }
    let cmd = &buf[cmd_start..i];
    while i < n && buf[i] == b' ' {
        i += 1;
    }
    let arg = &buf[i..n];
    match cmd {
        b"help" => {
            // **Task M3（2026-08-16）**：NORMAL 下 help 分组；VERIFY 的 J
            // 相位 help 行逐字不变（B1–J 判定零漂移）。
            if quiet() {
                help_grouped();
            } else {
                putstr("[sos-services] service-shell: help — commands: echo <text> / run <app> [args...] / ps / ls [path] / cd [path] / cat <path> / mkdir <path> / write <path> <text> / rm <path> / snapshot <name> / rollback <branch> / caps [pid] / blktest / exit (NORMAL: non-builtin commands exec /bin via PATH, D52)\n");
            }
        }
        // 内建命令（两种模式）：cd（cwd 是 shell 进程状态）、exit（shell
        // 生命周期）、help。空行仅提示。
        b"cd" => cd_cmd(arg),
        b"exit" => exit_cmd(),
        b"" => {
            // 空行：仅提示。
        }
        _ => {
            // **Task M2（D52）**：NORMAL 下非内建（cd/exit/help 除外）一律
            // /bin/<cmd> PATH 查找 → exec（真实 /bin 命令族）；VERIFY 的
            // J 相位内建命令保留原样（B1–J 判定逐字不回归——`if quiet()`
            // 分流，内建代码保留但 NORMAL 不走）。
            if quiet() {
                // **Task N3（2026-08-16）**：about/feat/demo = shell 内建
                // （demo 编排为前台多步故事线——命令进程生命周期不适合；
                // 每 demo 全部经真实协议，禁止硬编码结果）。VERIFY 下这三
                // 名保持 unknown command（既有行为逐字不变）。
                match cmd {
                    b"about" => about_cmd(),
                    b"feat" => feat_cmd(),
                    b"demo" => demo_cmd(arg),
                    _ => exec_cmd(cmd, arg),
                }
            } else {
                match cmd {
                    b"echo" => {
                        put_arg(arg);
                        putstr("\n");
                    }
                    b"run" => run_cmd(arg),
                    b"ps" => ps_cmd(),
                    b"ls" => ls_cmd(arg),
                    b"cat" => cat_cmd(arg),
                    b"mkdir" => mkdir_cmd(arg),
                    b"write" => write_cmd(arg),
                    b"rm" => rm_cmd(arg),
                    b"snapshot" => snapshot_cmd(arg),
                    b"rollback" => rollback_cmd(arg),
                    b"caps" => caps_cmd(arg),
                    b"blktest" => blktest_cmd(),
                    _ => {
                        putstr("[sos-services] service-shell: unknown command: ");
                        put_arg(cmd);
                        putstr(" (type 'help' for command list)\n");
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Task M2（D52）：NORMAL 的 PATH 执行链——非内建命令经 vfs STAT 查找
// /bin/<cmd> → pm CMD_EXEC（argv 源 = 本进程 W 块 argv 字节区）→ 前台
// 存活探针等命令死亡（协议退出 / F1b 死亡接管）→ 回读行循环。
// 路径参数在 exec 前按 cwd 解析为绝对路径（命令 cwd 无关；M3 打磨提示符）。
// ---------------------------------------------------------------------------

/// NORMAL 的 unknown command 结构化行（PATH 查找失败——ENOENT 或其它
/// vfs 错误均可见，N1 不吞错误）。
fn unknown_command_line(cmd: &[u8], stat_err: Option<u32>) {
    putstr("[sos-services] service-shell: unknown command: ");
    put_arg(cmd);
    match stat_err {
        Some(e) if e == ERR_NOENT => {
            putstr(" (not in /bin — PATH lookup failed)\n");
        }
        Some(e) => {
            putstr(" (PATH lookup failed: vfs err ");
            putdec(e as usize);
            putstr(")\n");
        }
        None => {
            putstr(" (not in /bin — PATH lookup failed)\n");
        }
    }
}

/// argv 单元素追加（ARGV_VA = 本进程 W 块 SHELL_ARGV_OFF 起，NUL 分隔；
/// volatile——pm 经自身映射读同一 HPA，跨进程共享面纪律）。区上限
/// SHELL_ARGV_MAX 防御钳制。
fn append_exec_argv(tok: &[u8], mut cur: usize) -> Option<usize> {
    if cur + tok.len() + 1 > SHELL_ARGV_MAX {
        return None;
    }
    for b in tok {
        // SAFETY：ARGV_VA + cur 在本进程可写块内（cur ≤ SHELL_ARGV_MAX）。
        unsafe { core::ptr::write_volatile((ARGV_VA + cur) as *mut u8, *b) };
        cur += 1;
    }
    // SAFETY：同上一行。
    unsafe { core::ptr::write_volatile((ARGV_VA + cur) as *mut u8, 0) };
    Some(cur + 1)
}

/// exec 的 argv 字节区构建（返回总字节数含 NUL；超限 → None）。
/// - 路径类命令（ls/cat/mkdir/rm/write）：argv[1] 先经 [`resolve_path`]
///   解析为绝对路径（相对路径 = cwd 拼接；无参 ls = cwd 原样——POSIX 语义
///   + FS-1 review 修正）；write 的 argv[2] = 原始余段（文本内空格原样）；
///   cat/mkdir/rm/write 无参 → 零元素（app 打印 usage）。
/// - echo：argv[1] = 原始余段（旧内建 put_arg 语义同构）。
/// - 其余（run/ps/snapshot/rollback/caps/blktest）：按空格 tokenize。
fn build_exec_argv(cmd: &str, arg: &[u8]) -> Option<usize> {
    let mut argv_len = 0usize;
    if matches!(cmd, "ls" | "cat" | "mkdir" | "rm" | "write") {
        // 首 token = 路径；余段 = write 的文本。
        let mut i = 0usize;
        while i < arg.len() && arg[i] != b' ' {
            i += 1;
        }
        let path_tok = &arg[..i];
        let rest = &arg[i..];
        if cmd == "ls" {
            // 无参 ls = 列当前目录（resolve_path 空 arg → cwd 原样）。
            let (path, n) = resolve_path(path_tok);
            if n > 0 {
                argv_len = append_exec_argv(&path[..n], argv_len)?;
            }
        } else if !path_tok.is_empty() {
            let (path, n) = resolve_path(path_tok);
            if n > 0 {
                argv_len = append_exec_argv(&path[..n], argv_len)?;
            }
        }
        if cmd == "write" {
            // 去前导空格后余段原样为 argv[2]（非空时）。
            let mut j = 0usize;
            while j < rest.len() && rest[j] == b' ' {
                j += 1;
            }
            if j < rest.len() {
                argv_len = append_exec_argv(&rest[j..], argv_len)?;
            }
        }
        return Some(argv_len);
    }
    if cmd == "echo" {
        return append_exec_argv(arg, 0);
    }
    // tokenize（空段跳过；区上限防御）。
    let mut k = 0usize;
    while k < arg.len() {
        while k < arg.len() && arg[k] == b' ' {
            k += 1;
        }
        let start = k;
        while k < arg.len() && arg[k] != b' ' {
            k += 1;
        }
        if k > start {
            argv_len = append_exec_argv(&arg[start..k], argv_len)?;
        }
    }
    Some(argv_len)
}

/// NORMAL 非内建命令执行（/bin/<cmd> PATH 查找 → exec；A2/A3 裁决）：
/// 1. vfs STAT /bin/<cmd>（存在性；ENOENT/非文件 → unknown command 行）；
/// 2. 命令名 → tag（BIN_APPS 表——shell 已知命令集，未命中 = 内部不一致）；
/// 3. argv 字节区（路径类先解析为绝对路径，见 [`build_exec_argv`]）；
/// 4. pm CMD_EXEC（[4..8]=tag、[8..12]=argv_len、[12..16]=SHELL_ARGV_OFF
///    ——argv 源 = 本进程 W 块）→ wait_reply → 前台存活探针等命令死亡。
///
/// **W2（2026-08-17）授权自刷新**：timeboxed FS 授权（rdtime deadline）
/// 在本进程长时间后台空闲（B workspace 在 A 的命令相位期间空转 ~90s）
/// 后到期——STAT 得 CapDenied 时经 pm CMD_CAP_GRANT（demo caps 同款
/// 既有通路，零新协议）自刷新 FS_READ|FS_WRITE 并重试一次。刷新后
/// 每次 exec 的 pm 侧刷新（M2 handle_exec）维持授权链存活。
fn exec_cmd(cmd: &[u8], arg: &[u8]) {
    // 1. PATH 查找：vfs STAT /bin/<cmd>（FS_READ 权限——pm 在 boot 与每次
    // exec 时刷新本进程长授权）。
    let mut binpath = [0u8; PATH_MAX];
    let mut bn = 0usize;
    for b in b"/bin/" {
        binpath[bn] = *b;
        bn += 1;
    }
    if cmd.len() + 5 > PATH_MAX {
        unknown_command_line(cmd, None);
        return;
    }
    for b in cmd {
        binpath[bn] = *b;
        bn += 1;
    }
    let (mut err, mut kind, _) = fs_io(CMD_STAT, &binpath[..bn], bn, 0);
    if err == ERR_CAP_DENIED {
        // W2：长后台空闲后授权到期（CapExpired 已被 pm 消费 → 后续
        // CapDenied）——经 pm CMD_CAP_GRANT 自刷新（既有通路）并重试
        // 一次；重试仍失败则按结构化错误如实打印（不吞没）。
        putstr("[sos-services] service-shell: FS grant lapsed (long background idle) — self re-grant via pm CMD_CAP_GRANT (W2), retry PATH lookup\n");
        if shell_fs_regrant() {
            let (e2, k2, _) = fs_io(CMD_STAT, &binpath[..bn], bn, 0);
            err = e2;
            kind = k2;
        }
    }
    if err != 0 || kind != 1 {
        unknown_command_line(cmd, Some(err));
        return;
    }
    // 2. tag 查找。
    let cmd_str = core::str::from_utf8(cmd).unwrap_or("");
    let tag = match BIN_APPS.iter().find(|a| a.name == cmd_str) {
        Some(a) => a.tag,
        None => {
            unknown_command_line(cmd, None);
            return;
        }
    };
    // 3. argv 构建（路径解析在 exec 前——命令 cwd 无关）。
    let argv_len = match build_exec_argv(cmd_str, arg) {
        Some(l) => l,
        None => {
            putstr("[sos-services] service-shell: exec failed (argv too long)\n");
            return;
        }
    };
    // 4. pm CMD_EXEC。
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_EXEC;
    msg.payload[4..8].copy_from_slice(&tag.to_le_bytes());
    msg.payload[8..12].copy_from_slice(&(argv_len as u32).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&(SHELL_ARGV_OFF as u32).to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("[sos-services] service-shell: exec send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return;
    }
    let reply = wait_reply(PM_PID, CMD_EXEC);
    let reply_err = vu32(&reply, 4);
    let pid = vu64(&reply, 8) as usize;
    if reply_err != 0 || pid == 0 {
        putstr("[sos-services] service-shell: exec failed (err ");
        putdec(reply_err as usize);
        putstr(")\n");
        return;
    }
    // 前台独占：存活探针等命令死亡（协议退出 / F1b 死亡接管）后回提示符。
    let probe = send_msg_mut();
    *probe = Message::new();
    loop {
        let perr = syscall::ipc_send(pid, probe);
        if perr == Error::InvalidPid {
            break;
        }
        syscall::yield_now();
    }
}

/// run <name> [args...]：shell → pm（CMD_RUN）→ pm 分配区块 → **M1（D52）
/// argv 块写入**（argv 源 = 本进程可写块 argv 字节区——共享块数据面）→
/// assembler launch（store checkout 物化 + process_create，D48）→ pm
/// watch + 回复。argv 字节 = NUL 分隔（每参数一 NUL 终止；跳过连续空格
/// 产生的空段）；空 argv = len 0（`run hello`/`run crash` 不带 argv 行为
/// 逐字不变——invariant ③）。CMD_RUN 载荷：[4..8]=name tag、[8..12]=
/// argv_len u32、[12..16]=argv_off u32（块内 offset = SHELL_ARGV_OFF）。
/// **前台独占**：等 app 死亡（ipc_send 存活探针——活 → Success、死 →
/// InvalidPid）后才返回读行循环（job control 非目标，D49）。
fn run_cmd(arg: &[u8]) {
    // 首 token = app 名；其余（按空格分割） = argv 参数。
    let mut i = 0usize;
    while i < arg.len() && arg[i] != b' ' {
        i += 1;
    }
    let name = &arg[..i];
    let mut j = i;
    while j < arg.len() && arg[j] == b' ' {
        j += 1;
    }
    let args = &arg[j..];
    let tag = match name {
        b"hello" => APP_HELLO,
        b"crash" => APP_CRASH,
        b"echo" => APP_ECHO,
        _ => {
            putstr("[sos-services] service-shell: unknown app: ");
            put_arg(name);
            putstr(" (known: hello / crash / echo)\n");
            return;
        }
    };

    // argv 字节写入（NUL 分隔；区上限 SHELL_ARGV_MAX——行输入 ≤ 255B，
    // 钳制为防御）。write_volatile：本进程写、pm 经自身映射读同一 HPA
    // （跨进程共享面 O2 纪律，同 LINE_BASE）。
    let mut argv_len = 0usize;
    let mut k = 0usize;
    while k < args.len() {
        while k < args.len() && args[k] == b' ' {
            k += 1;
        }
        let start = k;
        while k < args.len() && args[k] != b' ' {
            k += 1;
        }
        if k == start {
            continue; // 尾随/连续空格
        }
        if argv_len + (k - start) + 1 > SHELL_ARGV_MAX {
            putstr("[sos-services] service-shell: run failed (argv too long)\n");
            return;
        }
        // SAFETY：ARGV_VA 在本进程可写块内；单 hart 顺序执行。
        for (off, b) in args[start..k].iter().enumerate() {
            unsafe { core::ptr::write_volatile((ARGV_VA + argv_len + off) as *mut u8, *b) };
        }
        argv_len += k - start;
        unsafe { core::ptr::write_volatile((ARGV_VA + argv_len) as *mut u8, 0) };
        argv_len += 1;
    }

    if !quiet() {
        putstr("[sos-services] service-shell: run ");
        put_arg(arg);
        putstr(" -> service-pm (J launch, D48)");
        if argv_len > 0 {
            putstr(" [argv ");
            putdec(argv_len);
            putstr("B @ block off 0x");
            puthex(SHELL_ARGV_OFF);
            putstr("]");
        }
        putstr("\n");
    }

    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_RUN;
    msg.payload[4..8].copy_from_slice(&tag.to_le_bytes());
    msg.payload[8..12].copy_from_slice(&(argv_len as u32).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&(SHELL_ARGV_OFF as u32).to_le_bytes());
    // **Task M2（D52）**：argv 源 HPA = 本进程自己的 W 块（[16..24] u64
    // LE——pm 据此瞬映射读取；语义与 M1 逐字不变，仅源声明化）。
    let own_hpa = unsafe { core::ptr::read_volatile(SHELL_BLK_HPA as *const u64) };
    msg.payload[16..24].copy_from_slice(&own_hpa.to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("[sos-services] service-shell: run send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return;
    }
    let reply = wait_reply(PM_PID, CMD_RUN);
    let reply_err = vu32(&reply, 4);
    let pid = vu64(&reply, 8) as usize;
    if reply_err != 0 || pid == 0 {
        putstr("[sos-services] service-shell: run failed (err ");
        putdec(reply_err as usize);
        putstr(")\n");
        return;
    }
    if !quiet() {
        putstr("[sos-services] service-shell: app pid ");
        putdec(pid);
        putstr(" running — foreground wait for app exit (exclusive console discipline, D49)\n");
    }

    // 存活探针等 app 死亡（hello：pm 协议退出；crash：F1b 死亡转换）。
    let probe = send_msg_mut();
    *probe = Message::new();
    loop {
        let perr = syscall::ipc_send(pid, probe);
        if perr == Error::InvalidPid {
            break;
        }
        syscall::yield_now();
    }
    if !quiet() {
        putstr("[sos-services] service-shell: app pid ");
        putdec(pid);
        putstr(" exited — console back to shell\n");
    }
}

/// ps：shell → pm（CMD_PS）→ pm 打印清单并回复条目数。
fn ps_cmd() {
    if !quiet() {
        putstr("[sos-services] service-shell: ps -> service-pm\n");
    }
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_PS;
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("[sos-services] service-shell: ps send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return;
    }
    let reply = wait_reply(PM_PID, CMD_PS);
    let count = vu64(&reply, 8) as usize;
    putstr("[sos-services] service-shell: ps -> ");
    putdec(count);
    putstr(" entries (list printed by service-pm)\n");
}

// ---------------------------------------------------------------------------
// Task N3（2026-08-16）：about / feat / demo 内建——引导故事线。**每 demo
// 全部经真实协议**（vfs IPC + 共享块数据面 / pm cap 命令组 / /bin exec 链
// / pm net 按需路径），禁止硬编码结果；错误路径不吞（N1 纪律）。
// ---------------------------------------------------------------------------

/// about：系统简介行（+ 体验入口提示）。
fn about_cmd() {
    putstr("[sos-services] service-shell: ScriptOS - a RISC-V microkernel research OS (QEMU virt): HS hypervisor (hivebase) + VS kernel + userland service stack (pm/mm/ipc-reg/store/assembler/blk/vfs/shell) with capabilities, CoW-snapshot filesystem and dynamic workspaces\n");
    putstr("[sos-services] service-shell: try 'help' (command groups), 'feat' (feature list), 'demo <feat>' (guided stories)\n");
}

/// feat：特性清单分组打印。
fn feat_cmd() {
    putstr("[sos-services] service-shell: ScriptOS features:\n");
    putstr("  fs:      ls/cat/mkdir/rm/write + snapshot/rollback (lorefs CoW snapshots at /, tmpfs at /tmp)\n");
    putstr("  caps:    caps [pid] - per-process cap snapshots + timeboxed grants + vfs interception (CapDenied)\n");
    putstr("  crash:   run crash - F1b death records, system survives (isolation)\n");
    putstr("  blk:     blktest - RAM disk 65536 x 512B shared-block data plane\n");
    putstr("  wasm:    wasm executor (VERIFY scenario capability - I/D46)\n");
    putstr("  net:     on-demand network channel service (virtio/simulated unified interface)\n");
    putstr("  ws:      ws list/create/status/destroy/restart - dynamic workspace guests\n");
    putstr("[sos-services] service-shell: try 'demo <feat>' - e.g. 'demo snapshot'\n");
}

/// help 分组（NORMAL；四组）。
fn help_grouped() {
    putstr("[sos-services] service-shell: help - command groups:\n");
    putstr("  file commands:    ls [path] / cat <path> / mkdir <path> / rm <path> / write <path> <text> / snapshot <name> / rollback <branch>\n");
    putstr("  system commands:  ps / caps [pid] / blktest / run <app> [args...] / ws <op> [id] / echo <text>\n");
    putstr("  builtins:         cd <path> / exit / help\n");
    putstr("  ScriptOS features: feat (list) / demo <snapshot|caps|crash|blk|wasm|net|ws> (guided stories) / about (system intro)\n");
}

/// demo <feat> 分发；无参/未知 → usage。
fn demo_cmd(arg: &[u8]) {
    match arg {
        b"snapshot" => demo_snapshot(),
        b"caps" => demo_caps(),
        b"crash" => demo_crash(),
        b"blk" => demo_blk(),
        b"wasm" => demo_wasm(),
        b"net" => demo_net(),
        b"ws" => demo_ws(),
        b"" => {
            putstr(
                "[sos-services] service-shell: usage: demo <snapshot|caps|crash|blk|wasm|net|ws>\n",
            );
        }
        _ => {
            putstr("[sos-services] service-shell: unknown demo: ");
            put_arg(arg);
            putstr(" (known: snapshot / caps / crash / blk / wasm / net / ws)\n");
        }
    }
}

/// demo 失败行（结构化——错误码如实打印，不吞）。
fn demo_fail(what: &str, err: u32) {
    putstr("[sos-services] service-shell: demo ");
    putstr(what);
    putstr(" -> ");
    putstr(vfs_err_name(err));
    putstr(" (structured, not silent)\n");
}

/// demo 写文件（text → DATA_VA → vfs CMD_WRITE；返回 err，0 = ok）。
fn demo_write_file(path: &[u8], text: &[u8]) -> u32 {
    if text.len() > FS_CONTENT_PRINT_MAX {
        return 0xFFFF_FFFF;
    }
    for (i, c) in text.iter().enumerate() {
        // SAFETY：DATA_VA + i 在本进程可写状态块内（≤1024）。
        unsafe { core::ptr::write_volatile((DATA_VA + i) as *mut u8, *c) };
    }
    fs_io(VFS_CMD_WRITE, path, path.len(), text.len() as u32).0
}

/// demo 读文件 → (err, 字节, 长度)（≤64B——demo 文本验证面；超出截断）。
fn demo_read_file(path: &[u8]) -> (u32, [u8; 64], usize) {
    let (err, len, _) = fs_io(VFS_CMD_READ, path, path.len(), 0);
    if err != 0 {
        return (err, [0u8; 64], 0);
    }
    let n = (len as usize).min(64);
    let mut out = [0u8; 64];
    for i in 0..n {
        // SAFETY：DATA_VA + i 在本进程可写状态块内（vfs 经 MM map 数据面写入）。
        out[i] = unsafe { core::ptr::read_volatile((DATA_VA + i) as *const u8) };
    }
    (0, out, n)
}

/// demo 读文件并逐字节断言（内容破坏 → spin 可见——禁止静默通过）。
fn demo_expect(path: &[u8], expected: &[u8], label: &str) -> bool {
    let (err, got, n) = demo_read_file(path);
    if err != 0 {
        demo_fail(label, err);
        return false;
    }
    if &got[..n] != expected {
        putstr("[sos-services] service-shell: demo ");
        putstr(label);
        putstr(": MISMATCH (got '");
        for i in 0..n {
            syscall::putchar(got[i]);
        }
        putstr("') — spin\n");
        loop {}
    }
    true
}

/// demo snapshot：lorefs 文件 → 快照分支 → 修改 → rollback → 复原证据
/// （全部经真实 vfs 协议 + store 分支语义；cwd 无关——绝对路径）。
fn demo_snapshot() {
    putstr("[sos-services] service-shell: demo snapshot: a lorefs file, a snapshot branch, an edit, a rollback that restores the original bytes (real vfs -> store protocol)\n");
    let path = b"/demo-snap.txt";
    // ① 初始内容（lorefs 树提交，分支 main）。
    let err = demo_write_file(path, b"hello v1");
    if err != 0 {
        demo_fail("snapshot: write hello v1", err);
        return;
    }
    putstr("[sos-services] service-shell: demo snapshot: write /demo-snap.txt 'hello v1' -> ok (lorefs tree commit)\n");
    // ② snapshot demo1（根挂载分支 create + switch）。
    let (err, seq, _) = fs_io(CMD_SNAPSHOT, b"demo1", 5, 0);
    if err != 0 {
        demo_fail("snapshot: snapshot demo1", err);
        return;
    }
    putstr("[sos-services] service-shell: demo snapshot: snapshot demo1 -> ok (branch created + switched, tip seq ");
    putdec(seq as usize);
    putstr(")\n");
    // ③ 修改（落在分支 demo1）。
    let err = demo_write_file(path, b"hello v2");
    if err != 0 {
        demo_fail("snapshot: write hello v2", err);
        return;
    }
    if !demo_expect(path, b"hello v2", "snapshot: read-back after edit") {
        return;
    }
    putstr("[sos-services] service-shell: demo snapshot: file now 'hello v2' (edit landed on branch demo1)\n");
    // ④ rollback main（分支 switch + 整树恢复）。
    let (err, _, _) = fs_io(CMD_ROLLBACK, b"main", 4, 0);
    if err != 0 {
        demo_fail("snapshot: rollback main", err);
        return;
    }
    // ⑤ 复原证据：逐字节比对（破坏 → spin，禁止静默）。
    if !demo_expect(path, b"hello v1", "snapshot: read-back after rollback") {
        return;
    }
    putstr("[sos-services] service-shell: demo snapshot: rollback evidence: /demo-snap.txt == 'hello v1' (byte-exact restoration)\n");
    // ⑥ 清理（rm 提交在 main 上）。
    let (err, _, _) = fs_io(CMD_RM, path, path.len(), 0);
    if err != 0 {
        demo_fail("snapshot: cleanup rm", err);
        return;
    }
    putstr("[sos-services] service-shell: demo snapshot: cleanup rm /demo-snap.txt -> ok\n");
}

/// demo caps：caps 查询展示（本进程 + 无 FS 权限的 pid 视角）→ 撤销自身
/// FS_READ → 真实 vfs CapDenied 拦截 → timeboxed 重授权 → 访问恢复证据
/// （全部经真实 pm cap 命令组；按 G 语义编排不绕过——撤销/拦截/重授权
/// 每一步都经 pm 判定）。
fn demo_caps() {
    putstr("[sos-services] service-shell: demo caps: per-process cap snapshots + timeboxed grants + vfs interception (real pm cap protocol)\n");
    // ① 本进程视角（四位如实展示）。
    caps_cmd(b"");
    // ② 无 FS 权限的 pid 视角（MM pid 2——快照来自 boot 期创建）。
    caps_cmd(b"2");
    // ③ 撤销自身 FS_READ（pm cap_revoke——临时授权表目标 pid 10）。
    if !demo_cap_revoke(CAP_FS_READ) {
        return;
    }
    putstr("[sos-services] service-shell: demo caps: FS_READ revoked for pid 10 (pm cap_revoke) - caps now:\n");
    caps_cmd(b"");
    // ④ 真实拦截：tmpfs 文件读取 → vfs → pm cap_query → CapDenied。
    let err = demo_write_file(b"/tmp/caps-demo.txt", b"secret");
    if err != 0 {
        demo_fail("caps: write /tmp/caps-demo.txt", err);
        demo_cap_grant(CAP_FS_READ);
        return;
    }
    let (err, _, _) = demo_read_file(b"/tmp/caps-demo.txt");
    if err == ERR_CAP_DENIED {
        putstr("[sos-services] service-shell: demo caps: interception: read /tmp/caps-demo.txt -> CapDenied (real vfs interception via pm cap_query)\n");
    } else {
        putstr("[sos-services] service-shell: demo caps: interception MISSING (read err ");
        putdec(err as usize);
        putstr(") — spin\n");
        loop {}
    }
    // ⑤ 重授权（timeboxed——demo 全程 + 交互余量）。
    if !demo_cap_grant(CAP_FS_READ) {
        return;
    }
    // ⑥ 访问恢复证据（逐字节比对）。
    if !demo_expect(
        b"/tmp/caps-demo.txt",
        b"secret",
        "caps: read-back after re-grant",
    ) {
        return;
    }
    putstr("[sos-services] service-shell: demo caps: access restored: read /tmp/caps-demo.txt -> 'secret' (re-granted FS_READ, timeboxed rdtime deadline)\n");
    // ⑦ 清理。
    let (err, _, _) = fs_io(
        CMD_RM,
        b"/tmp/caps-demo.txt",
        b"/tmp/caps-demo.txt".len(),
        0,
    );
    if err != 0 {
        demo_fail("caps: cleanup rm", err);
    }
}

/// demo caps 撤销步（CMD_CAP_REVOKE target=pid 10）；失败 → 结构化打印。
fn demo_cap_revoke(cap: u32) -> bool {
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_CAP_REVOKE;
    msg.payload[4..12].copy_from_slice(&(SHELL_PID as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&cap.to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("[sos-services] service-shell: demo caps: revoke send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return false;
    }
    let reply = wait_reply(PM_PID, CMD_CAP_REVOKE);
    let reply_err = vu32(&reply, 4);
    if reply_err != 0 {
        putstr("[sos-services] service-shell: demo caps: revoke failed err ");
        putdec(reply_err as usize);
        putstr("\n");
        return false;
    }
    true
}

/// demo caps 重授权步（CMD_CAP_GRANT target=pid 10，rdtime 时限 =
/// DEMO_FS_REGRANT_TICKS——与 normal_boot 长授权同款时长）。
fn demo_cap_grant(cap: u32) -> bool {
    let deadline = syscall::time() + DEMO_FS_REGRANT_TICKS;
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_CAP_GRANT;
    msg.payload[4..12].copy_from_slice(&(SHELL_PID as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&cap.to_le_bytes());
    msg.payload[16..24].copy_from_slice(&deadline.to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("[sos-services] service-shell: demo caps: grant send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return false;
    }
    let reply = wait_reply(PM_PID, CMD_CAP_GRANT);
    let reply_err = vu32(&reply, 4);
    if reply_err != 0 {
        putstr("[sos-services] service-shell: demo caps: grant failed err ");
        putdec(reply_err as usize);
        putstr("\n");
        return false;
    }
    true
}

/// W2（2026-08-17）：FS 授权自刷新（timeboxed 授权在长后台空闲后到期的
/// 恢复通路）——经 pm CMD_CAP_GRANT 重授**本进程与 pm 自身**的
/// FS_READ|FS_WRITE（demo caps 同款既有协议，零新协议/零新 pm 代码）：
/// 本进程的 STAT 权限 + pm 的 handle_exec vfs READ 权限（pm 以 pid 1
/// 身份读镜像块——长后台空闲后两者同批到期，实测 B 侧首命令链在 pm 的
/// READ 步 CapDenied）。时限 = DEMO_FS_REGRANT_TICKS（与 normal_boot
/// 长授权同款时长；随后每次 exec 的 pm 侧刷新维持授权链存活）。
/// 失败 → false（调用方结构化报错，不静默）。
fn shell_fs_regrant() -> bool {
    let mut failed = 0usize;
    if !grant_one(SHELL_PID, CAP_FS_READ) {
        failed += 1;
    }
    if !grant_one(SHELL_PID, CAP_FS_WRITE) {
        failed += 1;
    }
    if !grant_one(PM_PID, CAP_FS_READ) {
        failed += 1;
    }
    if !grant_one(PM_PID, CAP_FS_WRITE) {
        failed += 1;
    }
    if failed > 0 {
        putstr("[sos-services] service-shell: W2 FS re-grant FAILED (");
        putdec(failed);
        putstr(" caps) — subsequent PATH lookups will report CapDenied (structured, not silent)\n");
        return false;
    }
    true
}

/// 单个 cap 的 CMD_CAP_GRANT 往返（demo_cap_grant 同构；W2 自刷新用，
/// 目标可为本进程或 pm——pm 的 handle_cap_grant 对目标无限制）。
fn grant_one(target: usize, cap: u32) -> bool {
    let deadline = syscall::time() + DEMO_FS_REGRANT_TICKS;
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_CAP_GRANT;
    msg.payload[4..12].copy_from_slice(&(target as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&cap.to_le_bytes());
    msg.payload[16..24].copy_from_slice(&deadline.to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("[sos-services] service-shell: W2 grant send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return false;
    }
    let reply = wait_reply(PM_PID, CMD_CAP_GRANT);
    let reply_err = vu32(&reply, 4);
    if reply_err != 0 {
        putstr("[sos-services] service-shell: W2 grant reply err ");
        putdec(reply_err as usize);
        putstr("\n");
        return false;
    }
    true
}

/// demo crash：run crash → F1b 死亡接管证据 + 系统继续（真实 /bin/run
/// exec 链 → pm CMD_RUN → crash app 致命 fault → 死亡记录 → pm 失效）。
fn demo_crash() {
    putstr("[sos-services] service-shell: demo crash: launch a crashing app and watch F1b death takeover (real /bin/run exec chain)\n");
    exec_cmd(b"run", b"crash");
    putstr("[sos-services] service-shell: demo crash: app died - see death record + pm invalidation above; shell continues (isolation evidence)\n");
}

/// demo blk：blktest（既有 /bin exec 链 + 真实共享块数据面往返）。
fn demo_blk() {
    putstr("[sos-services] service-shell: demo blk: RAM disk block device roundtrip via /bin/blktest (real exec chain + shared-block data plane)\n");
    exec_cmd(b"blktest", b"");
    putstr("[sos-services] service-shell: demo blk: byte-exact roundtrip + out-of-range negative + size geometry above\n");
}

/// demo wasm：**说明性降级（架构师预授权，如实不伪装）**——NORMAL 下
/// exec 服务未常驻（FS-1 稳态裁决），wasm 执行器为 VERIFY 场景能力。
/// 真实现状证据 = pm CMD_PS 协议清单（pid 9 exec = not-created）。
fn demo_wasm() {
    putstr("[sos-services] service-shell: demo wasm: wasm executor (Task I/D46) - dual-track interpreter runs wasm MVP modules in VERIFY scenarios (evidence: 'WASM42', 74 instructions, 6 print syscall roundtrips)\n");
    putstr("[sos-services] service-shell: demo wasm: NORMAL reality - exec service is NOT resident (FS-1 ruling: steady state = store/blk/vfs/shell only); no wasm runner is provisioned here - honest statement, not simulated\n");
    ps_cmd();
    putstr("[sos-services] service-shell: demo wasm: the ps list above shows pid 9 (exec) not-created - current-state evidence; run './run.sh' (VERIFY) for the live wasm scenario\n");
}

/// demo net：pm 按需创建/退出（FS-1 裁决①——NORMAL 不常驻 net）。shell
/// 前台等 pm 的 CMD_NET_DEMO 回复（证据行全链由 pm 打印；回复值 =
/// 真实协议实测——rx_bytes/throughput 由 CMD_METRICS 产生，禁止硬编码）。
fn demo_net() {
    putstr("[sos-services] service-shell: demo net: on-demand net service (FS-1 ruling: not resident in NORMAL); pm creates it for this demo and tears it down afterwards (real protocol)\n");
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_NET_DEMO;
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("[sos-services] service-shell: demo net: send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return;
    }
    let reply = wait_reply(PM_PID, CMD_NET_DEMO);
    let reply_err = vu32(&reply, 4);
    let rx_bytes = vu64(&reply, 8);
    let tp = vu64(&reply, 16);
    if reply_err != 0 {
        putstr("[sos-services] service-shell: demo net failed (pm err ");
        putdec(reply_err as usize);
        putstr(")\n");
        return;
    }
    putstr("[sos-services] service-shell: demo net: round complete - rx_bytes ");
    putdec(rx_bytes as usize);
    putstr(", throughput_bps ");
    putdec(tp as usize);
    putstr(" (pm reply: real CMD_METRICS values)\n");
    putstr("[sos-services] service-shell: demo net: net exited via pm protocol, blocks returned to pool - steady state restored (pm evidence lines above)\n");
}

/// demo ws：ws list/create/status/destroy/restart 全经 /bin/ws exec 链
/// （syscall 12 → HS guest 表——不绕过 W1 通路）。
fn demo_ws() {
    putstr("[sos-services] service-shell: demo ws: workspace lifecycle via /bin/ws exec chain (syscall 12 -> HS guest table: list/create/status/destroy/restart, address reuse)\n");
    exec_cmd(b"ws", b"list");
    exec_cmd(b"ws", b"create");
    exec_cmd(b"ws", b"status 2");
    exec_cmd(b"ws", b"destroy 2");
    exec_cmd(b"ws", b"create");
    exec_cmd(b"ws", b"restart 2");
    exec_cmd(b"ws", b"destroy 2");
    exec_cmd(b"ws", b"list");
    putstr("[sos-services] service-shell: demo ws: create -> destroy -> create same region (address reuse) + restart + net-zero close; see ws lines above\n");
}

// ---------------------------------------------------------------------------
// FS-1（D51）文件命令：全部经 vfs IPC + 共享块数据面（本进程可写状态块
// = 客户端区块；path @ PATH_VA、内容/ls 结果 @ DATA_VA）。cwd = 本进程
// 状态（相对路径拼接为绝对后发给 vfs）。结构化错误可见打印，vfs 缺席
// （GO 未携带 vfs pid = 0）不静默降级。禁止 IPC 消息流冒充文件内容。
// ---------------------------------------------------------------------------

/// 相对路径解析：绝对路径原样；相对路径 = cwd + "/" + arg（cwd="/" 时
/// cwd + arg）。不做 `.`/`..` 归一化（vfs 拒绝——结构化 BadPath）。
/// 返回 (path 字节, 长度)；路径超长 → (空, 0)。
fn resolve_path(arg: &[u8]) -> ([u8; PATH_MAX], usize) {
    let cwd_len = unsafe { core::ptr::read_volatile(CWD_LEN as *const u32) } as usize;
    let mut out = [0u8; PATH_MAX];
    let mut n = 0usize;
    if arg.first() == Some(&b'/') {
        n = arg.len().min(PATH_MAX);
        out[..n].copy_from_slice(&arg[..n]);
        return (out, n);
    }
    // **架构师 review 修正（2026-08-16）**：空 arg（如无参 `ls`）= 当前
    // 目录——直接返回 cwd 原样（含长度），不加分隔符。旧逻辑对 cwd="/tmp"
    // 的空 arg 走相对拼接分支拼出 "/tmp/"（尾斜杠）→ vfs split_path 拒绝
    // → EINVAL（实测 `service-vfs: ls /tmp/ -> EINVAL(bad path)`）；POSIX
    // 语义下无参 ls = 列当前目录。mkdir/write/cat/rm 的空参在各自命令
    // 入口已走 usage 分支，不经过本函数，不受影响。
    if arg.is_empty() {
        if cwd_len > 0 && cwd_len <= PATH_MAX {
            for i in 0..cwd_len {
                out[i] = unsafe { core::ptr::read_volatile((CWD_BASE + i) as *const u8) };
            }
            return (out, cwd_len);
        }
        // cwd 未初始化（GO 前异常态）→ 空路径由调用方 usage/错误分支处理。
        return (out, 0);
    }
    // cwd（≤128）+ 1 + arg（≤255）→ 截断到 PATH_MAX。
    if cwd_len > 0 && cwd_len <= PATH_MAX {
        for i in 0..cwd_len {
            out[i] = unsafe { core::ptr::read_volatile((CWD_BASE + i) as *const u8) };
        }
        n = cwd_len;
        let is_root = cwd_len == 1 && out[0] == b'/';
        if !is_root && n < PATH_MAX {
            out[n] = b'/';
            n += 1;
        }
    }
    let mut i = 0usize;
    while n < PATH_MAX && i < arg.len() {
        out[n] = arg[i];
        n += 1;
        i += 1;
    }
    (out, n)
}

/// 写 path 字节到客户端区块 PATH_VA（volatile——跨 ecall 共享面纪律）。
fn put_path_bytes(path: &[u8], len: usize) {
    for i in 0..len {
        // SAFETY：PATH_VA + i 在本进程可写状态块内（i < 128）。
        unsafe { core::ptr::write_volatile((PATH_VA + i) as *mut u8, path[i]) };
    }
}

/// vfs 单次请求（cmd + path + 内容长度）：path → PATH_VA、请求 → vfs、
/// 等回复。返回 (err, val0, val1)。vfs 缺席（pid 0）→ (0xFFFF, 0, 0)。
fn fs_io(cmd: u8, path: &[u8], path_len: usize, data_len: u32) -> (u32, u64, u64) {
    let vfs = unsafe { core::ptr::read_volatile(VFS_PID_FIELD as *const u32) } as usize;
    if vfs == 0 {
        putstr("[sos-services] service-shell: vfs absent (GO carried no vfs pid) — structured error, not silent\n");
        return (0xFFFF_FFFF, 0, 0);
    }
    let hpa = unsafe { core::ptr::read_volatile(SHELL_BLK_HPA as *const u64) } as usize;
    put_path_bytes(path, path_len);
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = cmd;
    msg.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&(PATH_OFF as u32).to_le_bytes());
    msg.payload[16..20].copy_from_slice(&(path_len as u32).to_le_bytes());
    msg.payload[20..24].copy_from_slice(&(DATA_OFF as u32).to_le_bytes());
    msg.payload[24..28].copy_from_slice(&data_len.to_le_bytes());
    let serr = syscall::ipc_send(vfs, msg);
    if serr != Error::Success {
        putstr("[sos-services] service-shell: vfs send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return (0xFFFF_FFFF, 0, 0);
    }
    let reply = wait_reply(vfs, cmd);
    (vu32(&reply, 4), vu64(&reply, 8), vu64(&reply, 16))
}

/// vfs 错误码 → 名字（结构化错误可见打印；不吞错误）。
fn vfs_err_name(code: u32) -> &'static str {
    match code {
        ERR_NOENT => "ENOENT",
        ERR_ISDIR => "EISDIR",
        ERR_NOTDIR => "ENOTDIR",
        ERR_EXISTS => "EEXIST",
        ERR_NOSPC => "ENOSPC",
        ERR_CAP_DENIED => "CapDenied",
        ERR_STORE => "Store",
        ERR_NAMETOOLONG => "ENAMETOOLONG",
        ERR_ROFS => "EROFS",
        _ => "Error",
    }
}

/// 从 DATA_VA 读回 n 字节并打印（cat/ls 结果输出；内容为 ASCII）。
fn print_data(n: usize) {
    let cap = n.min(FS_CONTENT_PRINT_MAX);
    for i in 0..cap {
        let b = unsafe { core::ptr::read_volatile((DATA_VA + i) as *const u8) };
        syscall::putchar(b);
    }
}

/// 打印上限（ls 结果/cat 内容；防止超长输出淹没判定）。
const FS_CONTENT_PRINT_MAX: usize = 1024;

/// ls [path]：vfs CMD_LS → DATA 区 = newline 分隔名字行 → 原样打印。
fn ls_cmd(arg: &[u8]) {
    let (path, n) = resolve_path(arg);
    if n == 0 {
        putstr("[sos-services] service-shell: usage: ls [path]\n");
        return;
    }
    if !quiet() {
        putstr("[sos-services] service-shell: ls ");
        put_arg(arg);
        putstr(" -> service-vfs (path via shared block data plane)\n");
    }
    let (err, len, count) = fs_io(CMD_LS, &path, n, 0);
    if err == 0 {
        print_data(len as usize);
        putstr("[sos-services] service-shell: ls -> ");
        putdec(count as usize);
        putstr(" entries (names printed above)\n");
    } else {
        putstr("[sos-services] service-shell: ls ");
        put_arg(arg);
        putstr(" -> ");
        putstr(vfs_err_name(err));
        putstr(" (structured, not silent)\n");
    }
}

/// cd [path]：相对路径解析 → vfs CMD_STAT 校验目录 → 更新 cwd 状态。
fn cd_cmd(arg: &[u8]) {
    if arg.is_empty() {
        putstr("[sos-services] service-shell: usage: cd <path>\n");
        return;
    }
    let (path, n) = resolve_path(arg);
    if n == 0 {
        putstr("[sos-services] service-shell: cd: path too long\n");
        return;
    }
    if !quiet() {
        putstr("[sos-services] service-shell: cd ");
        put_arg(arg);
        putstr(" -> service-vfs stat\n");
    }
    let (err, kind, _) = fs_io(CMD_STAT, &path, n, 0);
    if err != 0 {
        putstr("[sos-services] service-shell: cd ");
        put_arg(arg);
        putstr(" -> ");
        putstr(vfs_err_name(err));
        putstr(" (structured, not silent)\n");
        return;
    }
    if kind != 2 {
        // kind 1 = file——cd 到文件 = NotADirectory 语义。
        putstr("[sos-services] service-shell: cd ");
        put_arg(arg);
        putstr(" -> ENOTDIR (target is a file, structured)\n");
        return;
    }
    // 存 cwd（n ≤ 128）。
    for i in 0..n {
        // SAFETY：CWD_BASE + i 在本进程可写状态块内。
        unsafe { core::ptr::write_volatile((CWD_BASE + i) as *mut u8, path[i]) };
    }
    unsafe { core::ptr::write_volatile(CWD_LEN as *mut u32, n as u32) };
    // 三模式 debug 分级（2026-08-17）：cd 委托行 = N1 例外证据行——
    // 'D'/'V' 打印（interactive-debug 判定锚点）、'N' 纯净静默（cwd 状态
    // 更新语义不变——提示符仍带 cwd）。
    if !clean() {
        putstr("[sos-services] service-shell: cd -> ok (cwd = ");
        for i in 0..n {
            // SAFETY：同上（volatile 读）。
            syscall::putchar(unsafe { core::ptr::read_volatile((CWD_BASE + i) as *const u8) });
        }
        putstr(")\n");
    }
}

/// cat <path>：vfs CMD_READ → 内容在 DATA 区 → 打印。VERIFY J 相位本进程
/// 快照无 FS_READ → vfs 的 D40③ 同款 interception 结构化 CapDenied
/// （判定等价迁移：拦截点从 store checkout 迁至 vfs read，2026-08-16）。
fn cat_cmd(arg: &[u8]) {
    if arg.is_empty() {
        putstr("[sos-services] service-shell: usage: cat <path>\n");
        return;
    }
    let (path, n) = resolve_path(arg);
    if n == 0 {
        putstr("[sos-services] service-shell: cat: path too long\n");
        return;
    }
    if !quiet() {
        putstr("[sos-services] service-shell: cat ");
        put_arg(arg);
        putstr(" -> service-vfs read\n");
    }
    let (err, len, _) = fs_io(VFS_CMD_READ, &path, n, 0);
    if err == ERR_CAP_DENIED {
        putstr("[sos-services] service-shell: cat ");
        put_arg(arg);
        putstr(" -> CapDenied (no CAP_FS_READ; D40-3 interception at vfs)\n");
    } else if err == 0 {
        print_data(len as usize);
        putstr("\n");
    } else {
        putstr("[sos-services] service-shell: cat ");
        put_arg(arg);
        putstr(" -> ");
        putstr(vfs_err_name(err));
        putstr(" (structured, not silent)\n");
    }
}

/// mkdir <path>：vfs CMD_MKDIR。
fn mkdir_cmd(arg: &[u8]) {
    if arg.is_empty() {
        putstr("[sos-services] service-shell: usage: mkdir <path>\n");
        return;
    }
    let (path, n) = resolve_path(arg);
    if n == 0 {
        putstr("[sos-services] service-shell: mkdir: path too long\n");
        return;
    }
    if !quiet() {
        putstr("[sos-services] service-shell: mkdir ");
        put_arg(arg);
        putstr(" -> service-vfs\n");
    }
    let (err, _, _) = fs_io(CMD_MKDIR, &path, n, 0);
    if err == 0 {
        putstr("[sos-services] service-shell: mkdir ");
        put_arg(arg);
        putstr(" -> ok\n");
    } else {
        putstr("[sos-services] service-shell: mkdir ");
        put_arg(arg);
        putstr(" -> ");
        putstr(vfs_err_name(err));
        putstr(" (structured, not silent)\n");
    }
}

/// write <path> <text>：内容写 DATA 区 → vfs CMD_WRITE。
fn write_cmd(arg: &[u8]) {
    if arg.is_empty() {
        putstr("[sos-services] service-shell: usage: write <path> <text>\n");
        return;
    }
    // 首个空格分割 path 与 text（text 可为空 = 写空内容）。
    let mut split = arg.len();
    for (i, c) in arg.iter().enumerate() {
        if *c == b' ' {
            split = i;
            break;
        }
    }
    let (path, n) = resolve_path(&arg[..split]);
    if n == 0 {
        putstr("[sos-services] service-shell: write: path too long\n");
        return;
    }
    let mut text = &arg[split..];
    // 去前导空格。
    while text.first() == Some(&b' ') {
        text = &text[1..];
    }
    if text.len() > FS_CONTENT_PRINT_MAX {
        putstr("[sos-services] service-shell: write: text too long (> 1024)\n");
        return;
    }
    // 内容 → DATA 区（volatile；vfs 经 MM map 数据面读取）。
    for (i, c) in text.iter().enumerate() {
        // SAFETY：DATA_VA + i 在本进程可写状态块内（≤1024）。
        unsafe { core::ptr::write_volatile((DATA_VA + i) as *mut u8, *c) };
    }
    if !quiet() {
        putstr("[sos-services] service-shell: write ");
        put_arg(&arg[..split]);
        putstr(" -> service-vfs (content via shared block data plane)\n");
    }
    let (err, len, _) = fs_io(VFS_CMD_WRITE, &path, n, text.len() as u32);
    if err == 0 {
        putstr("[sos-services] service-shell: write -> ok (");
        putdec(len as usize);
        putstr(" bytes)\n");
    } else {
        putstr("[sos-services] service-shell: write ");
        put_arg(&arg[..split]);
        putstr(" -> ");
        putstr(vfs_err_name(err));
        putstr(" (structured, not silent)\n");
    }
}

/// rm <path>：vfs CMD_RM（目录 → EISDIR，vfs 结构化拒绝）。
fn rm_cmd(arg: &[u8]) {
    if arg.is_empty() {
        putstr("[sos-services] service-shell: usage: rm <path>\n");
        return;
    }
    let (path, n) = resolve_path(arg);
    if n == 0 {
        putstr("[sos-services] service-shell: rm: path too long\n");
        return;
    }
    if !quiet() {
        putstr("[sos-services] service-shell: rm ");
        put_arg(arg);
        putstr(" -> service-vfs\n");
    }
    let (err, _, _) = fs_io(CMD_RM, &path, n, 0);
    if err == 0 {
        putstr("[sos-services] service-shell: rm ");
        put_arg(arg);
        putstr(" -> ok\n");
    } else {
        putstr("[sos-services] service-shell: rm ");
        put_arg(arg);
        putstr(" -> ");
        putstr(vfs_err_name(err));
        putstr(" (structured, not silent)\n");
    }
}

/// FS-1（D51）：snapshot <name>——**vfs CMD_SNAPSHOT**（根挂载分支语义：
/// vfs 内部 = lore 仓库分支 create + switch + FS tip 记忆，与既有 snapshot
/// 同源；本命令需 CAP_FS_WRITE）。回复值 0 = 分支 tip seq。
fn snapshot_cmd(arg: &[u8]) {
    if arg.is_empty() {
        putstr("[sos-services] service-shell: usage: snapshot <name>\n");
        return;
    }
    if !quiet() {
        putstr("[sos-services] service-shell: snapshot ");
        put_arg(arg);
        putstr(" -> service-vfs root-mount branch create + switch (D51)\n");
    }
    let (err, seq, _) = fs_io(CMD_SNAPSHOT, arg, arg.len(), 0);
    if err == 0 {
        putstr("[sos-services] service-shell: snapshot ");
        put_arg(arg);
        putstr(" -> ok (branch created, tip seq ");
        putdec(seq as usize);
        putstr(")\n");
    } else {
        putstr("[sos-services] service-shell: snapshot ");
        put_arg(arg);
        putstr(" -> ");
        putstr(vfs_err_name(err));
        putstr(" (structured, not silent)\n");
    }
}

/// FS-1（D51）：rollback <branch>——**vfs CMD_ROLLBACK**（根挂载分支语义：
/// 分支 switch + 整树恢复；需 CAP_FS_WRITE）。
fn rollback_cmd(arg: &[u8]) {
    if arg.is_empty() {
        putstr("[sos-services] service-shell: usage: rollback <branch>\n");
        return;
    }
    if !quiet() {
        putstr("[sos-services] service-shell: rollback ");
        put_arg(arg);
        putstr(" -> service-vfs root-mount branch switch + tree restore (D51)\n");
    }
    let (err, _, _) = fs_io(CMD_ROLLBACK, arg, arg.len(), 0);
    if err == 0 {
        putstr("[sos-services] service-shell: rollback ");
        put_arg(arg);
        putstr(" -> ok (branch switched)\n");
    } else {
        putstr("[sos-services] service-shell: rollback ");
        put_arg(arg);
        putstr(" -> ");
        putstr(vfs_err_name(err));
        putstr(" (structured, not silent)\n");
    }
}

/// J4（D50）/FS-1：caps [pid]——pm CMD_CAP_QUERY 四位查询（STORE_READ/
/// IPC_USE/FS_READ/FS_WRITE）→ 打印权限集（默认目标 = 本进程 pid 10；
/// 策略在 pm、shell 不内嵌权限逻辑，D45）。FS 权限授权如实展示。
fn caps_cmd(arg: &[u8]) {
    let pid = if arg.is_empty() {
        SHELL_PID
    } else {
        parse_pid(arg).unwrap_or(SHELL_PID)
    };
    let store_read = cap_query(pid, CAP_STORE_READ);
    let ipc_use = cap_query(pid, CAP_IPC_USE);
    let fs_read = cap_query(pid, CAP_FS_READ);
    let fs_write = cap_query(pid, CAP_FS_WRITE);
    putstr("[sos-services] service-shell: caps ");
    putdec(pid);
    putstr(" -> {");
    let mut first = true;
    if store_read {
        putstr("STORE_READ");
        first = false;
    }
    if ipc_use {
        if !first {
            putstr(", ");
        }
        putstr("IPC_USE");
        first = false;
    }
    if fs_read {
        if !first {
            putstr(", ");
        }
        putstr("FS_READ");
        first = false;
    }
    if fs_write {
        if !first {
            putstr(", ");
        }
        putstr("FS_WRITE");
    }
    putstr("} (pm cap_query, D45)\n");
}

/// 单次 pm cap_query（Success = 快照含权或授权有效；其余 → 不含权）。
fn cap_query(target: usize, cap: u32) -> bool {
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_CAP_QUERY;
    msg.payload[4..12].copy_from_slice(&(target as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&cap.to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("[sos-services] service-shell: cap query send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return false;
    }
    let reply = wait_reply(PM_PID, CMD_CAP_QUERY);
    vu32(&reply, 4) == Error::Success as u32
}

/// J4（D50）：blktest——块设备往返（真实数据面：内核 map_block 共享映射
/// 经 blk 搬运，禁止 IPC 消息流冒充）：
/// 1. 本进程可写状态块 offset 0x10000 写 512B 确定性模式；
/// 2. blk CMD_WRITE(块 42, 共享块 HPA, offset) → 共享块 → RAM disk；
/// 3. 缓冲破坏（0xAA 覆写）；
/// 4. blk CMD_READ(块 42, ...) → RAM disk → 共享块；
/// 5. 逐字节校验 → 往返校验行；
/// 6. 越界块号 65536 → ERR_OUT_OF_RANGE 结构化负向；
/// 7. CMD_SIZE → 65536 块 × 512B 几何行。
///
/// **J4 实测根因与修复（2026-08-15）**：blktest MISMATCH 根因 =
/// BLK_BUF_VA 几何不一致：旧值 0x40500000 落在可写块内 offset 1MiB
/// （0x40400000 + 0x100000），而 blk 载荷 offset = 0x10000（64KiB），
/// 读写位相差 0xF0000；调试实测写/破坏/校验三环一致落 0x40500000、
/// blk 读 64KiB 恒零（内核 S 模式直读同 HPA 佐证）。修复 = BLK_BUF_VA
/// 对齐 0x40410000（offset 0x10000 的真实 VA）。运行时加载 buf +
/// volatile + 小函数 #[inline(never)] 保留为跨 ecall 纪律（Task I
/// payload_u32 / pm 同病类）与布局隔离纵深，非本 bug 的修复机制。
fn blktest_cmd() {
    if !quiet() {
        putstr("[sos-services] service-shell: blktest -> service-blk (pid 11) shared-block data plane (D50)\n");
    }
    // SAFETY：SHELL_BLK_HPA/SHELL_BUF_VA 在可写区块内；本进程唯一写入者。
    let hpa = unsafe { core::ptr::read_volatile(SHELL_BLK_HPA as *const u64) } as usize;
    let buf = unsafe { core::ptr::read_volatile(SHELL_BUF_VA as *const u64) } as usize;
    if hpa == 0 || buf == 0 {
        putstr("[sos-services] service-shell: blktest -> no block HPA/buffer VA (GO extension missing)\n");
        return;
    }
    // 1. 确定性模式（byte i = (i*37+11) & 0xFF；函数内部自载 buf + volatile）。
    write_pattern();
    // 2. blk write（共享块 → RAM disk 块 42）。
    let err = blk_io(CMD_WRITE, BLK_TEST_BLOCK, hpa, BLK_BUF_OFF);
    if err != ERR_SUCCESS {
        putstr("[sos-services] service-shell: blktest write -> blk error ");
        putdec(err as usize);
        putstr(" (structured, not silent)\n");
        return;
    }
    // 3. 缓冲破坏。
    corrupt_buffer();
    // 4. blk read（RAM disk 块 42 → 共享块）。
    let err = blk_io(CMD_READ, BLK_TEST_BLOCK, hpa, BLK_BUF_OFF);
    if err != ERR_SUCCESS {
        putstr("[sos-services] service-shell: blktest read -> blk error ");
        putdec(err as usize);
        putstr(" (structured, not silent)\n");
        return;
    }
    // 5. 逐字节校验。
    if !verify_pattern() {
        // buf 内容由先前 blk ecall 写入：按跨 ecall 纪律 volatile 读。
        let m = unsafe { core::ptr::read_volatile(buf as *const u32) };
        putstr(
            "[sos-services] service-shell: blktest -> MISMATCH (roundtrip corrupted, buf first4=0x",
        );
        puthex(m as usize);
        putstr("), spin\n");
        loop {}
    }
    putstr("[sos-services] service-shell: blktest -> read/write roundtrip byte-exact (block 42, 512B via service-blk shared-block data plane)\n");

    // 6. 越界块号负向（结构化错误）。
    let err = blk_io(CMD_READ, BLOCK_COUNT as u64, hpa, BLK_BUF_OFF);
    if err == ERR_OUT_OF_RANGE {
        putstr("[sos-services] service-shell: blktest -> out-of-range block ");
        putdec(BLOCK_COUNT);
        putstr(" = structured OutOfRange\n");
    } else {
        putstr("[sos-services] service-shell: blktest -> out-of-range unexpected err ");
        putdec(err as usize);
        putstr(", spin\n");
        loop {}
    }

    // 7. size 几何行。
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_SIZE;
    let serr = syscall::ipc_send(BLK_PID, msg);
    if serr != Error::Success {
        putstr("[sos-services] service-shell: blktest size send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return;
    }
    let reply = wait_reply(BLK_PID, CMD_SIZE);
    if vu32(&reply, 4) != ERR_SUCCESS
        || vu64(&reply, 8) != BLOCK_COUNT as u64
        || vu64(&reply, 16) != BLOCK_SIZE as u64
    {
        putstr("[sos-services] service-shell: blktest size -> mismatch, spin\n");
        loop {}
    }
    putstr("[sos-services] service-shell: blktest -> size ok (");
    putdec(vu64(&reply, 8) as usize);
    putstr(" blocks x ");
    putdec(vu64(&reply, 16) as usize);
    putstr("B)\n");
}

/// blk read/write 请求（运行时 hpa/offset 参数）→ 回复 err。
fn blk_io(cmd: u8, block_no: u64, hpa: usize, offset: u32) -> u32 {
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = cmd;
    msg.payload[4..12].copy_from_slice(&block_no.to_le_bytes());
    msg.payload[12..20].copy_from_slice(&(hpa as u64).to_le_bytes());
    msg.payload[20..24].copy_from_slice(&offset.to_le_bytes());
    let serr = syscall::ipc_send(BLK_PID, msg);
    if serr != Error::Success {
        putstr("[sos-services] service-shell: blk io send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return ERR_INVALID_ARG as u32;
    }
    let reply = wait_reply(BLK_PID, cmd);
    vu32(&reply, 4)
}

/// 写 512B 确定性模式（函数内部自载 buf：read_volatile(SHELL_BUF_VA)，
/// 调用点零传参；volatile 写：跨 ecall 纪律，Task I payload_u32 / pm
/// 同病类先例）。
/// **#[inline(never)]**：布局隔离纵深（本函数若内联进 blktest_cmd 会与
/// 其余环合并成大函数，寄存器压力叠加，riscv64 后端，Task J 行长同病类
/// 先例；独立编译单元化获得单独寄存器分配）。
#[inline(never)]
fn write_pattern() {
    // SAFETY：SHELL_BUF_VA 在可写区块内；GO 时写入真实缓冲 VA（本进程唯一写入者）。
    let buf = unsafe { core::ptr::read_volatile(SHELL_BUF_VA as *const u64) } as usize;
    for i in 0..BLOCK_SIZE {
        let b = ((i as u32).wrapping_mul(37).wrapping_add(11) & 0xFF) as u8;
        // SAFETY：buf 由可写块内的运行时值给出（GO 时写入），512B 在 2MiB 内。
        unsafe { core::ptr::write_volatile((buf + i) as *mut u8, b) };
    }
}

/// 破坏缓冲（0xAA 覆写 512B；内部自载 buf + volatile；#[inline(never)]
/// 理由见 write_pattern）。
#[inline(never)]
fn corrupt_buffer() {
    // SAFETY：同 write_pattern。
    let buf = unsafe { core::ptr::read_volatile(SHELL_BUF_VA as *const u64) } as usize;
    for i in 0..BLOCK_SIZE {
        // SAFETY：同 write_pattern。
        unsafe { core::ptr::write_volatile((buf + i) as *mut u8, 0xAA) };
    }
}

/// 逐字节校验确定性模式（内部自载 buf + volatile 读；#[inline(never)]
/// 理由见 write_pattern）。
#[inline(never)]
fn verify_pattern() -> bool {
    // SAFETY：同 write_pattern。
    let buf = unsafe { core::ptr::read_volatile(SHELL_BUF_VA as *const u64) } as usize;
    for i in 0..BLOCK_SIZE {
        let expect = ((i as u32).wrapping_mul(37).wrapping_add(11) & 0xFF) as u8;
        // SAFETY：同 write_pattern（volatile 读）。
        let got = unsafe { core::ptr::read_volatile((buf + i) as *const u8) };
        if got != expect {
            return false;
        }
    }
    true
}

/// 十进制 pid 解析（纯数字；失败返回 None）。
fn parse_pid(arg: &[u8]) -> Option<usize> {
    if arg.is_empty() || arg.len() > 3 {
        return None;
    }
    let mut v = 0usize;
    for c in arg {
        if !(b'0'..=b'9').contains(c) {
            return None;
        }
        v = v * 10 + (c - b'0') as usize;
    }
    Some(v)
}

/// exit：shell → pm 退出协议（D43）→ 批准 → 内核 exit。
/// N1：协议步骤行（exit -> pm / exit_request sent / exit granted）包
/// `if !quiet()` gate——pm 侧 pid 10 exit granted 判定行（run.sh Task K）
/// 不受影响（pm 侧打印，N1 例外保留）。
fn exit_cmd() {
    if !quiet() {
        putstr("[sos-services] service-shell: exit -> pm exit protocol (D43)\n");
    }
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_EXIT_REQUEST;
    let serr = syscall::ipc_send(PM_PID, msg);
    if !quiet() {
        putstr("[sos-services] service-shell: exit_request sent to service-pm (pid 1), err ");
        putdec(serr as usize);
        putstr("\n");
    }
    loop {
        let rmsg = recv_msg_mut();
        let err = syscall::ipc_recv(rmsg);
        // sender/命令均 volatile 判别（理由见 GO 等待注释）。
        let sender = unsafe { core::ptr::read_volatile(&rmsg.sender as *const u32) };
        let cmd = unsafe { core::ptr::read_volatile(rmsg.payload.as_ptr()) };
        if err == Error::Success && sender as usize == PM_PID && cmd == CMD_EXIT_REQUEST {
            break;
        }
    }
    if !quiet() {
        putstr("[sos-services] service-shell: exit granted by service-pm — kernel exit (pm protocol final step)\n");
    }
    syscall::process_exit();
}

/// 等待指定 sender + 命令回显的回复（非匹配消息忽略——本进程只接收自己
/// 请求的回复；单 hart 顺序执行下无并发流量）。
/// **FS-1 实测修复（2026-08-16）**：返回拷贝必须逐字段 volatile——普通
/// `*rmsg` 拷贝被 O2 把块地址放进 t1 寄存器跨 ecall 复用，内核 trap 路径
/// 破坏 t1（RISC-V t 寄存器 caller-saved 而 asm! 契约未声明 clobber）→
/// ecall 后以 t1=0 读 0x28 页错误（fatal scause=13 stval=0x28 实测）。
/// volatile 读每次真实加载，地址不跨 ecall 缓存（本仓库既有 payload_u32
/// 同病类纪律）。
fn wait_reply(sender: usize, cmd: u8) -> Message {
    loop {
        let rmsg = recv_msg_mut();
        let err = syscall::ipc_recv(rmsg);
        // volatile：内核在 ecall 期间写入。
        let s = unsafe { core::ptr::read_volatile(&rmsg.sender as *const u32) };
        let c = unsafe { core::ptr::read_volatile(rmsg.payload.as_ptr()) };
        if err == Error::Success && s as usize == sender && c == cmd {
            // 逐字段 volatile 拷贝（理由见函数注释）。
            let mut out = Message::new();
            out.sender = s;
            out.recver = unsafe { core::ptr::read_volatile(&rmsg.recver as *const u32) };
            for i in 0..32 {
                out.payload[i] = unsafe { core::ptr::read_volatile(rmsg.payload.as_ptr().add(i)) };
            }
            return out;
        }
    }
}

/// Message.payload 的 4 字节对齐 offset 读 u32（volatile 强制真实加载——
/// 依据见 service_pm payload_u32：O2 跨 ecall 陈旧寄存器误调度，Task I 实测）。
fn vu32(msg: &Message, off: usize) -> u32 {
    // SAFETY：off 4 对齐；Message 布局见 shared/ 契约。
    unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(off) as *const u32) }
}

/// Message.payload 的 4 字节对齐 offset 读 u64（两个 volatile u32 组合，
/// 避免 8 字节对齐假设；理由见 [`vu32`]）。
fn vu64(msg: &Message, off: usize) -> u64 {
    (vu32(msg, off) as u64) | ((vu32(msg, off + 4) as u64) << 32)
}

/// 行长（u32 LE @ LEN_PTR）。
#[inline]
fn line_len() -> usize {
    // SAFETY：LEN_PTR 在可写区块内；本进程唯一写入者。
    unsafe { core::ptr::read_volatile(LEN_PTR as *const u32) as usize }
}

fn set_len(n: usize) {
    // SAFETY：同 line_len。
    unsafe { core::ptr::write_volatile(LEN_PTR as *mut u32, n as u32) }
}

fn line_reset() {
    set_len(0);
}

fn put_arg(arg: &[u8]) {
    // 参数为纯 ASCII 输入（读行过滤 0x20..0x7f）；按字节打印。
    for c in arg {
        syscall::putchar(*c);
    }
}

fn prompt() {
    // **Task M3（2026-08-16）**：NORMAL 提示符带 cwd（`sos:/>` /
    // `sos:/tmp>`——cwd 已在本进程状态，打印时拼接）；VERIFY 逐字不变
    // （`sos> `，B1–J 判定零漂移）。
    // **W2（2026-08-16）**：NORMAL 提示符加 workspace 身份前缀 [A]/[B]
    // （标签 = GO 时 op 6 查询的自身 ws id——0='A'/非 0='B'）。VERIFY
    // 路径不加前缀（逐字不变）。
    if quiet() {
        // SAFETY：WS_TAG_FIELD 在可写状态块内；本进程唯一写入者（GO 时一次）。
        let tag = unsafe { core::ptr::read_volatile(WS_TAG_FIELD as *const u8) };
        syscall::putchar(b'[');
        syscall::putchar(tag);
        syscall::putchar(b']');
        putstr("sos:");
        let n = unsafe { core::ptr::read_volatile(CWD_LEN as *const u32) } as usize;
        let m = n.min(PATH_MAX);
        for i in 0..m {
            // SAFETY：CWD_BASE + i 在可写状态块内；本进程唯一写入者。
            syscall::putchar(unsafe { core::ptr::read_volatile((CWD_BASE + i) as *const u8) });
        }
        putstr("> ");
    } else {
        putstr("sos> ");
    }
}

#[inline]
fn send_msg_mut() -> &'static mut Message {
    // SAFETY：固定 VA 的可写区块；本进程唯一使用者（单 hart 顺序执行）。
    unsafe { &mut *(SEND_MSG as *mut Message) }
}

#[inline]
fn recv_msg_mut() -> &'static mut Message {
    // SAFETY：同 send_msg_mut。
    unsafe { &mut *(RECV_MSG as *mut Message) }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[sos-services] service-shell PANIC: ");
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
