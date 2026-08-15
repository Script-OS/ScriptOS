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
//!   栈 0x40400000..0x40404000（16KiB，向下生长）、读行缓冲
//!   0x40404000..0x40404100（256B）、消息缓冲 0x40404104 起（send/recv
//!   各 40B）。
//!
//! 行为（D49）：读行循环——getchar syscall 11 轮询（非阻塞：NoData →
//! yield，输入缓冲在本进程，内核不缓存）+ echo + backspace（0x7f/0x08，
//! 回显 "\x08 \x08"）；命令表 help/echo/run/ps/cat/exit + **J4（D50）追加
//! snapshot/rollback/caps/blktest**；
//! **前台独占控制台**（run 后 ipc_send 存活探针等 app 死亡才继续读输入）；
//! cat 向 store checkout（G 的 D40③ interception 检查点——本进程快照经
//! G 用户级 revoke 无 STORE_READ → CapDenied 结构化错误行，不绕过）；
//! exit 走 pm 退出协议（exit_request → 批准 → 内核 exit）。
//!
//! J4（D50）能力操作（全部经既有服务协议，shell 只加命令分支，不内嵌
//! 存储/权限逻辑）：
//! - `snapshot <name>`：store CMD_BRANCH(BRANCH_CREATE) 创建分支 →
//!   CMD_BRANCH_TIP 取新分支 tip（seq + 地址前 8 字节）→ 打印结果行。
//! - `rollback <name>`：store CMD_BRANCH(BRANCH_SWITCH) 分支切换 → 打印结果。
//! - `caps [pid]`：pm CMD_CAP_QUERY 双位查询（STORE_READ/IPC_USE）→
//!   打印权限集（默认目标 = 本进程 pid 10）。
//! - `blktest`：块设备往返——本进程可写状态块内缓冲（offset 0x10000）写
//!   512B 确定性模式 → blk write(块 42, 共享块 HPA, offset) → 缓冲破坏 →
//!   blk read → 逐字节校验（数据面 = 内核 map_block 共享映射经 blk 搬运，
//!   禁止 IPC 消息流冒充）+ 越界块号结构化负向 + size 几何行。
//!   GO 消息携带本进程块 HPA（pm 在 GO 时写入 payload[4..12]）。

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::panic::PanicInfo;

global_asm!(include_str!("../../shell_entry.S"));

use shared::{Error, Message};
use sos_services::blk_protocol::{
    BLK_PID, BLOCK_COUNT, BLOCK_SIZE, CMD_READ, CMD_SIZE, CMD_WRITE, ERR_INVALID_ARG,
    ERR_OUT_OF_RANGE, ERR_SUCCESS,
};
use sos_services::cap_protocol::{CAP_IPC_USE, CAP_STORE_READ, CMD_CAP_QUERY};
use sos_services::console::{putdec, puthex, putstr};
use sos_services::pm_protocol::PM_PID;
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::shell_protocol::{APP_CRASH, APP_HELLO, CMD_PS, CMD_RUN, J_GO_MAGIC, SHELL_PID};
use sos_services::store_protocol::{
    BRANCH_CREATE, BRANCH_SWITCH, CMD_BRANCH, CMD_BRANCH_TIP, CMD_CHECKOUT, ERR_CAP_DENIED,
    ERR_SUCCESS as STORE_ERR_SUCCESS, ST_PID,
};
use sos_services::syscall;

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
/// GO 等待时写入本字段——blktest 的共享块数据面参数）。
const SHELL_BLK_HPA: usize = 0x4040_4154;
/// blktest 数据缓冲 VA（u64 LE；GO 时写入本字段 = 0x40410000：可写块内
/// offset 0x10000 的真实 VA（块 VA 基址 0x40400000 + 0x10000），与 blk
/// 载荷 offset 契约（BLK_BUF_OFF）几何一致。运行时经 read_volatile 载入
/// （跨 ecall 纪律 + 布局隔离纵深，见 blktest_cmd 注释））。
const SHELL_BUF_VA: usize = 0x4040_415C;
/// blktest 数据缓冲 VA 值（块内 offset 0x10000；GO 时存入 SHELL_BUF_VA）。
const BLK_BUF_VA: usize = 0x4041_0000;
/// blktest 缓冲在块内的 offset。
const BLK_BUF_OFF: u32 = 0x10000;
/// blktest 的块号（42——POC 任意块号；往返校验的真实块号寻址证据）。
const BLK_TEST_BLOCK: u64 = 42;

/// 服务入口（shell_entry.S 设置栈后调用；不返回）。
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    putstr("[sos-services] service-shell: boot at VA 0x40000000 (pid 10, well-known shell; image from package cache 0x89600000 R|X, writable state at 0x40400000, D49)\n");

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
    // J4（D50）：blktest 缓冲 VA 亦存入可写块（运行时加载，见 SHELL_BUF_VA
    // 注释：跨 ecall 纪律 + 布局隔离纵深）。
    unsafe { core::ptr::write_volatile(SHELL_BUF_VA as *mut u64, BLK_BUF_VA as u64) };
    putstr("[sos-services] service-shell: go received — read-line loop (getchar syscall 11 non-blocking poll + yield; commands: help/echo/run/ps/cat/snapshot/rollback/caps/blktest/exit)\n");

    line_reset();
    prompt();
    loop {
        let (err, ch) = syscall::getchar();
        if err == Error::NoData {
            // 非阻塞语义：无输入 → yield，输入缓冲在本进程（内核不缓存）。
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
            putstr("[sos-services] service-shell: help — commands: echo <text> / run <hello|crash> / ps / cat <rev> / snapshot <name> / rollback <branch> / caps [pid] / blktest / exit\n");
        }
        b"echo" => {
            put_arg(arg);
            putstr("\n");
        }
        b"run" => run_cmd(arg),
        b"ps" => ps_cmd(),
        b"cat" => cat_cmd(arg),
        b"snapshot" => snapshot_cmd(arg),
        b"rollback" => rollback_cmd(arg),
        b"caps" => caps_cmd(arg),
        b"blktest" => blktest_cmd(),
        b"exit" => exit_cmd(),
        b"" => {
            // 空行：仅提示。
        }
        _ => {
            putstr("[sos-services] service-shell: unknown command: ");
            put_arg(cmd);
            putstr(" (type 'help' for command list)\n");
        }
    }
}

/// run <hello|crash>：shell → pm（CMD_RUN）→ pm 分配区块 → assembler
/// launch（store checkout 物化 + process_create，D48）→ pm watch + 回复。
/// **前台独占**：等 app 死亡（ipc_send 存活探针——活 → Success、死 →
/// InvalidPid）后才返回读行循环（job control 非目标，D49）。
fn run_cmd(arg: &[u8]) {
    let tag = match arg {
        b"hello" => APP_HELLO,
        b"crash" => APP_CRASH,
        _ => {
            putstr("[sos-services] service-shell: unknown app: ");
            put_arg(arg);
            putstr(" (known: hello / crash)\n");
            return;
        }
    };
    putstr("[sos-services] service-shell: run ");
    put_arg(arg);
    putstr(" -> service-pm (J launch, D48)\n");

    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_RUN;
    msg.payload[4..8].copy_from_slice(&tag.to_le_bytes());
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
    putstr("[sos-services] service-shell: app pid ");
    putdec(pid);
    putstr(" running — foreground wait for app exit (exclusive console discipline, D49)\n");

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
    putstr("[sos-services] service-shell: app pid ");
    putdec(pid);
    putstr(" exited — console back to shell\n");
}

/// ps：shell → pm（CMD_PS）→ pm 打印清单并回复条目数。
fn ps_cmd() {
    putstr("[sos-services] service-shell: ps -> service-pm\n");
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

/// cat <rev>：shell → store checkout。本进程快照经 G 的用户级 revoke 无
/// STORE_READ → store 的 D40③ interception 检查点结构化拒绝 CapDenied
/// （G 的语义，不绕过——cap 检查先于区块/revision 使用，见
/// service_store handle_checkout）。rev 参数仅回显，不参与判别。
fn cat_cmd(arg: &[u8]) {
    if arg.is_empty() {
        putstr("[sos-services] service-shell: usage: cat <rev>\n");
        return;
    }
    putstr("[sos-services] service-shell: cat ");
    put_arg(arg);
    putstr(" -> service-store checkout\n");
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_CHECKOUT;
    // hpa = 0：cap 检查先于区块使用（handle_checkout 的 interception 在
    // mm_map/rev 读取之前）——本进程无 STORE_READ，hpa 不会被触碰。
    msg.payload[4..12].copy_from_slice(&0u64.to_le_bytes());
    let serr = syscall::ipc_send(ST_PID, msg);
    if serr != Error::Success {
        putstr("[sos-services] service-shell: cat send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return;
    }
    let reply = wait_reply(ST_PID, CMD_CHECKOUT);
    let reply_err = vu32(&reply, 4);
    if reply_err == ERR_CAP_DENIED {
        putstr("[sos-services] service-shell: cat ");
        put_arg(arg);
        putstr(" -> CapDenied (no CAP_STORE_READ; D40-3 interception at store)\n");
    } else {
        putstr("[sos-services] service-shell: cat: unexpected reply err ");
        putdec(reply_err as usize);
        putstr(" — structured, not silent\n");
    }
}

/// J4（D50）：snapshot <name>——store CMD_BRANCH(BRANCH_CREATE) 创建分支 →
/// CMD_BRANCH_TIP 取新分支 tip → 打印结果（分支创建真实经 store 协议，
/// 禁止硬编码结果）。分支名 ≤4 字符（空格填充为 4 字节标签，与 store
/// 分支名语义一致）。
fn snapshot_cmd(arg: &[u8]) {
    if arg.is_empty() {
        putstr("[sos-services] service-shell: usage: snapshot <name>\n");
        return;
    }
    let tag = name_tag(arg);
    putstr("[sos-services] service-shell: snapshot ");
    put_arg(arg);
    putstr(" -> service-store branch create (D50)\n");
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_BRANCH;
    msg.payload[4..8].copy_from_slice(&BRANCH_CREATE.to_le_bytes());
    msg.payload[8..12].copy_from_slice(&tag.to_le_bytes());
    let serr = syscall::ipc_send(ST_PID, msg);
    if serr != Error::Success {
        putstr("[sos-services] service-shell: snapshot send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return;
    }
    let reply = wait_reply(ST_PID, CMD_BRANCH);
    let reply_err = vu32(&reply, 4);
    if reply_err != STORE_ERR_SUCCESS {
        putstr("[sos-services] service-shell: snapshot ");
        put_arg(arg);
        putstr(" -> store error ");
        putdec(reply_err as usize);
        putstr(" (structured, not silent)\n");
        return;
    }
    // 新分支 tip（真实查询：seq + revision 前 8 字节；完整地址见 store 日志）。
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_BRANCH_TIP;
    msg.payload[4..8].copy_from_slice(&tag.to_le_bytes());
    let serr = syscall::ipc_send(ST_PID, msg);
    if serr != Error::Success {
        putstr("[sos-services] service-shell: snapshot tip send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return;
    }
    let reply = wait_reply(ST_PID, CMD_BRANCH_TIP);
    let reply_err = vu32(&reply, 4);
    if reply_err != STORE_ERR_SUCCESS {
        putstr("[sos-services] service-shell: snapshot tip -> store error ");
        putdec(reply_err as usize);
        putstr(" (structured, not silent)\n");
        return;
    }
    let seq = vu64(&reply, 8);
    putstr("[sos-services] service-shell: snapshot ");
    put_arg(arg);
    putstr(" -> ok (branch created, tip seq ");
    putdec(seq as usize);
    putstr(")\n");
}

/// J4（D50）：rollback <branch>——store CMD_BRANCH(BRANCH_SWITCH) 分支
/// 切换/检出 → 打印结果（真实经 store 协议，禁止硬编码）。
fn rollback_cmd(arg: &[u8]) {
    if arg.is_empty() {
        putstr("[sos-services] service-shell: usage: rollback <branch>\n");
        return;
    }
    let tag = name_tag(arg);
    putstr("[sos-services] service-shell: rollback ");
    put_arg(arg);
    putstr(" -> service-store branch switch (D50)\n");
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_BRANCH;
    msg.payload[4..8].copy_from_slice(&BRANCH_SWITCH.to_le_bytes());
    msg.payload[8..12].copy_from_slice(&tag.to_le_bytes());
    let serr = syscall::ipc_send(ST_PID, msg);
    if serr != Error::Success {
        putstr("[sos-services] service-shell: rollback send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return;
    }
    let reply = wait_reply(ST_PID, CMD_BRANCH);
    let reply_err = vu32(&reply, 4);
    if reply_err == STORE_ERR_SUCCESS {
        putstr("[sos-services] service-shell: rollback ");
        put_arg(arg);
        putstr(" -> ok (branch switched)\n");
    } else {
        putstr("[sos-services] service-shell: rollback ");
        put_arg(arg);
        putstr(" -> store error ");
        putdec(reply_err as usize);
        putstr(" (structured, not silent)\n");
    }
}

/// J4（D50）：caps [pid]——pm CMD_CAP_QUERY 双位查询（STORE_READ/IPC_USE）
/// → 打印权限集（默认目标 = 本进程 pid 10；策略在 pm、shell 不内嵌权限
/// 逻辑，D45）。
fn caps_cmd(arg: &[u8]) {
    let pid = if arg.is_empty() {
        SHELL_PID
    } else {
        parse_pid(arg).unwrap_or(SHELL_PID)
    };
    let store_read = cap_query(pid, CAP_STORE_READ);
    let ipc_use = cap_query(pid, CAP_IPC_USE);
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
    putstr("[sos-services] service-shell: blktest -> service-blk (pid 11) shared-block data plane (D50)\n");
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
        putstr("[sos-services] service-shell: blktest -> MISMATCH (roundtrip corrupted, buf first4=0x");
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
    if vu32(&reply, 4) != ERR_SUCCESS || vu64(&reply, 8) != BLOCK_COUNT as u64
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

/// 4 字节标签（分支名 ≤4 字符，空格填充；与 store branch_name 去尾随空格
/// 语义互指）。超长截断。
fn name_tag(arg: &[u8]) -> u32 {
    let mut tag = [b' '; 4];
    let n = if arg.len() > 4 { 4 } else { arg.len() };
    for i in 0..n {
        tag[i] = arg[i];
    }
    u32::from_le_bytes(tag)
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
fn exit_cmd() {
    putstr("[sos-services] service-shell: exit -> pm exit protocol (D43)\n");
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_EXIT_REQUEST;
    let serr = syscall::ipc_send(PM_PID, msg);
    putstr("[sos-services] service-shell: exit_request sent to service-pm (pid 1), err ");
    putdec(serr as usize);
    putstr("\n");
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
    putstr("[sos-services] service-shell: exit granted by service-pm — kernel exit (pm protocol final step)\n");
    syscall::process_exit();
}

/// 等待指定 sender + 命令回显的回复（非匹配消息忽略——本进程只接收自己
/// 请求的回复；单 hart 顺序执行下无并发流量）。
fn wait_reply(sender: usize, cmd: u8) -> Message {
    loop {
        let rmsg = recv_msg_mut();
        let err = syscall::ipc_recv(rmsg);
        // volatile：内核在 ecall 期间写入。
        let s = unsafe { core::ptr::read_volatile(&rmsg.sender as *const u32) };
        let c = unsafe { core::ptr::read_volatile(rmsg.payload.as_ptr()) };
        if err == Error::Success && s as usize == sender && c == cmd {
            return *rmsg;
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
    putstr("sos> ");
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
