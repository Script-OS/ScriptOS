//! service-assembler —— 包装配器服务（Task F1，well-known pid 8，D36/D39/D42/D43）。
//!
//! VU 用户态进程：独立 Sv39 根（E5）、统一链接 VA 0x40000000、镜像 HPA
//! 0x86600000（QEMU loader 装入，run.sh）；由 service-pm 在 D1 done 预创建
//! （彼时 slot 0–7 全占用，确定性落入 slot 8 = pid 8，D44）。
//!
//! 职责（D36：装配图解析 / 版本策略 / reconciliation 为 SoS 层用户态编排
//! 服务）：
//! - 装配图解析：图 = 声明式条目树（条目名、包 revision、realm），图本身
//!   经 store commit 成为内容寻址对象（图 revision = commit，D39）。
//! - 包内容：包描述符 = （d 依赖键表、p 提供键表、内容 revision 指向 store
//!   对象）；装配时经 store checkout 物化 + 校验（内容可达证据）。
//! - 统一键空间绑定（D42）：p 键经 IPC-REG register-asm 注册为装配器条目
//!   provider（库绑定，随装配图条目存活）；d 键经 lookup 解析——命中进程
//!   provider = 系统级（E12 日志 + bind-dep 运行时依赖边），命中装配器
//!   条目 = 图内绑定，未命中 = 依赖不可满足。
//! - **增量 reconciliation**（Cordis 收敛语义，D39）：改一个 entry → 仅该
//!   子树重装配（diff 驱动，未动条目不重新 checkout/注册/解析——「rest
//!   untouched」为真实跳过）。
//! - **撤包顺序（D40①）**：条目移除时依赖者先撤（解绑 + 停用日志先出）、
//!   提供者后回收（p 键注销日志后出）——日志顺序可证。
//! - **L-Raise（D40②）**：包启动失败（如依赖键未注册）→ 回滚该条目已装
//!   效应（注销已注册 p 键）→ 失败记录在条目 + 不自动重试（后续 reconcile
//!   不触碰失败条目，失败日志只出现一次）。
//! - **收敛检查**：静止状态 ≡ 从零装配——对当前图重新解析（纯函数）与活
//!   绑定表/注册表状态逐项比对，一致才打印 converged 证据行。
//!
//! F1 场景（本进程自驱，接 E2b OK 之后；编排 = 场景驱动与装配语义同进程，
//! 与 client-store 驱动 E2b 场景同模式）：
//!   G1（lib + app）装配可见 → G2（app v2）增量行 → G3（撤 lib）app 先停、
//!   lib 后回收 → G4（badpkg 依赖 miss）L-Raise 回滚 + 不重试 → G5（cli
//!   依赖 stor）E12 命中 → 收敛 → F1 OK → 退出级联（store → 本进程 → MM
//!   → IPC-REG → pm 自退，全部走 pm 退出协议）。
//!
//! 无堆（固定数组，不声明 global_allocator）；内容数据面 = 本进程的 MM
//! 区块（VA 0x50000000）经 store 共享映射读写，逐字节语义真实。

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::cell::UnsafeCell;
use core::panic::PanicInfo;

global_asm!(include_str!("../../entry.S"));

use shared::{Error, Message};
use sos_services::asm_protocol::{
    CODE_MAGIC, GRAPH_ENTRY_SIZE, GRAPH_MAGIC, GRAPH_OFF_COUNT, GRAPH_OFF_ENTRIES, GRAPH_OFF_MAGIC,
    GRAPH_TOTAL, KEY_APP, KEY_BADK, KEY_CLI, KEY_LIB, KEY_MISS, MAX_ENTRIES, MAX_KEYS, PKG_MAGIC,
    PKG_OFF_CODE_LEN, PKG_OFF_CODE_REV, PKG_OFF_D_COUNT, PKG_OFF_D_KEYS, PKG_OFF_MAGIC,
    PKG_OFF_P_COUNT, PKG_OFF_P_KEYS, PKG_TOTAL, REALM_DEFAULT,
};
use sos_services::console::{putdec, puthex, putstr};
use sos_services::mm_protocol::{CMD_ALLOC, CMD_FREE, PERM_RW};
use sos_services::pm_protocol::{IP_PID, MAGIC_WITHDRAW, MAGIC_WITHDRAW_ACK, PM_PID};
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::quiet;
use sos_services::reg_protocol::{
    CMD_BIND_DEP, CMD_DEREG_ASM, CMD_LOOKUP, CMD_REGISTER_ASM, KIND_ASM_ENTRY, KIND_PROC,
};
use sos_services::shell_protocol::{
    APP_VA_ASM, CMD_LAUNCH, CRASH_LEN, ECHO_LEN, ECHO_RAMDISK_VA, HELLO_CACHE_VA, HELLO_LEN,
    WHICH_CRASH, WHICH_ECHO, WHICH_HELLO,
};
use sos_services::store_protocol::{
    ASM_PID, CMD_CHECKOUT, CMD_COMMIT, CMD_SHUTDOWN, ERR_SUCCESS, MAGIC_F1_TERMINAL, MAGIC_GO_F1,
    MAGIC_PREP_READY, NAME_STOR, ST_PID,
};
use sos_services::syscall;

/// MM 的 well-known pid。
const MM_PID: usize = 2;
/// 本进程区块映射 VA（MM alloc 默认）。
const BLOCK_VA: usize = 0x5000_0000;
/// 代码内容对象长度（|CODE_MAGIC u32|label u32|零填充| = 64B）。
const CODE_LEN: usize = 64;

/// 绑定记录（d 键 → provider）。
#[derive(Clone, Copy)]
struct Binding {
    d_key: u32,
    /// KIND_PROC（系统进程 provider）/ KIND_ASM_ENTRY（图内条目）。
    kind: u32,
    /// provider pid（proc）或装配器自身 pid（asm 条目一律 owner=装配器）。
    pid: usize,
    /// 图内条目的名字（asm kind 有效；proc kind 为 0）。
    provider: u32,
    used: bool,
}

const EMPTY_BINDING: Binding = Binding {
    d_key: 0,
    kind: 0,
    pid: 0,
    provider: 0,
    used: false,
};

/// 装配图条目（实例化状态）。
#[derive(Clone, Copy)]
struct Entry {
    name: u32,
    pkg_rev: [u8; 32],
    realm: u32,
    present: bool,
    p_keys: [u32; MAX_KEYS],
    p_count: usize,
    /// p 键是否已注册在统一键空间（IPC-REG）。
    reg: [bool; MAX_KEYS],
    d_keys: [u32; MAX_KEYS],
    d_count: usize,
    bind: [Binding; MAX_KEYS],
    /// L-Raise：启动失败记录在条目（不自动重试——后续 reconcile 跳过）。
    failed: bool,
    /// 依赖被撤（提供者移除）→ 停用（不提供、不绑定，非失败）。
    inactive: bool,
}

const EMPTY_ENTRY: Entry = Entry {
    name: 0,
    pkg_rev: [0; 32],
    realm: 0,
    present: false,
    p_keys: [0; MAX_KEYS],
    p_count: 0,
    reg: [false; MAX_KEYS],
    d_keys: [0; MAX_KEYS],
    d_count: 0,
    bind: [EMPTY_BINDING; MAX_KEYS],
    failed: false,
    inactive: false,
};

/// 条目表（单 hart 顺序执行）。
struct Entries(UnsafeCell<[Entry; MAX_ENTRIES]>);
/// SAFETY：单 hart 顺序执行（VU 进程无多核、无并发路径）。
unsafe impl Sync for Entries {}
static ENTRIES: Entries = Entries(UnsafeCell::new([EMPTY_ENTRY; MAX_ENTRIES]));

/// 内容区块 HPA（MM alloc 返回；store 数据面映射用）。
struct ScratchHpa(UnsafeCell<usize>);
/// SAFETY：同 Entries。
unsafe impl Sync for ScratchHpa {}
static SCRATCH_HPA: ScratchHpa = ScratchHpa(UnsafeCell::new(0));

// ---- Task J（D48）：launch 的包内容 revision（j_prep 提交）----
/// hello app 内容 revision（j_prep 经 store commit 写回）。
struct HelloRev(UnsafeCell<[u8; 32]>);
/// SAFETY：单 hart 顺序执行。
unsafe impl Sync for HelloRev {}
static HELLO_REV: HelloRev = HelloRev(UnsafeCell::new([0; 32]));
/// 崩溃 app 内容 revision（64 零字节 = 全 unimp；首指令非法 → F1b 死亡转换）。
struct CrashRev(UnsafeCell<[u8; 32]>);
/// SAFETY：单 hart 顺序执行。
unsafe impl Sync for CrashRev {}
static CRASH_REV: CrashRev = CrashRev(UnsafeCell::new([0; 32]));
/// **Task M1（D52）**：echo 命令 app 内容 revision（j_prep 提交——镜像自
/// RAM disk 0x8A400000 直读，HELLO 同款包内容路径）。
struct EchoRev(UnsafeCell<[u8; 32]>);
/// SAFETY：单 hart 顺序执行。
unsafe impl Sync for EchoRev {}
static ECHO_REV: EchoRev = EchoRev(UnsafeCell::new([0; 32]));

/// recv 缓冲。
struct RecvBuf(UnsafeCell<Message>);
/// SAFETY：同 Entries。
unsafe impl Sync for RecvBuf {}
static RECV: RecvBuf = RecvBuf(UnsafeCell::new(Message::new()));

/// 发送缓冲。
struct SendBuf(UnsafeCell<Message>);
/// SAFETY：同 Entries。
unsafe impl Sync for SendBuf {}
static SEND: SendBuf = SendBuf(UnsafeCell::new(Message::new()));

/// 服务入口（entry.S 清 bss 后调用；不返回）。
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    putstr("[sos-services] service-assembler: boot at VA 0x40000000 (pid 8, well-known assembler; own Sv39 root, D36)\n");

    // 等 go（IPC-REG 在 E2b bye 后发送；Task K（NORMAL）下由 service-pm
    // 以同款 magic 发送——go 后按模式字节分流）。
    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        let err = syscall::ipc_recv(msg);
        if err == Error::Success && msg.payload[0..4] == MAGIC_GO_F1.to_le_bytes() {
            break;
        }
    }
    if !quiet() {
        putstr(
            "[sos-services] service-assembler: go received, starting F1 scenario (D39/D42/D43)\n",
        );
    }

    // 内容区块（装配器唯一的 MM 区块：图/包/代码对象的数据面）。
    let hpa = mm_alloc();
    // SAFETY：单 hart 顺序执行。
    unsafe { *SCRATCH_HPA.0.get() = hpa };
    if !quiet() {
        putstr("[sos-services] service-assembler: MM alloc -> HPA ");
        puthex(hpa);
        putstr(", VA 0x50000000 (assembly data block)\n");
    }

    // Task K（2026-08-15）：NORMAL 下 go 使其进入**服务主循环**（j_prep
    // 提交 launch 内容 + CMD_LAUNCH 服务 + store 退出级联的 withdraw 处理）
    // ——不跑装配场景；VERIFY 流程逐字不变。Task N1（2026-08-16）：模式
    // 判定收敛为 sos_services::quiet()。
    if quiet() {
        normal_service_loop();
    }
    f1_scenario();
    shutdown_cascade();
}

/// F1 场景五步（见模块头）。
fn f1_scenario() {
    let hpa = scratch_hpa();

    // ---- 内容对象与包描述符（经 store 数据面 commit）----
    let code_lib = commit_blob(hpa, u32::from_le_bytes(*b"lib1"));
    let code_app1 = commit_blob(hpa, u32::from_le_bytes(*b"app1"));
    let code_app2 = commit_blob(hpa, u32::from_le_bytes(*b"app2"));
    let code_bad = commit_blob(hpa, u32::from_le_bytes(*b"bad1"));
    let code_cli = commit_blob(hpa, u32::from_le_bytes(*b"cli1"));
    putstr("[sos-services] service-assembler: 5 code objects committed (content revisions in service-store)\n");

    let pkg_lib = commit_pkg(hpa, &[KEY_LIB], &[], &code_lib);
    let pkg_app1 = commit_pkg(hpa, &[KEY_APP], &[KEY_LIB], &code_app1);
    let pkg_app2 = commit_pkg(hpa, &[KEY_APP], &[KEY_LIB], &code_app2);
    let pkg_bad = commit_pkg(hpa, &[KEY_BADK], &[KEY_MISS], &code_bad);
    let pkg_cli = commit_pkg(hpa, &[KEY_CLI], &[NAME_STOR], &code_cli);
    putstr("[sos-services] service-assembler: 5 package descriptors committed (d/p keys + content revision, D39 peer-dependency format)\n");

    // ---- G1：lib + app → 装配可见 ----
    let g1 = commit_graph(hpa, &[(KEY_LIB, pkg_lib), (KEY_APP, pkg_app1)]);
    putstr("[sos-services] service-assembler: assembly graph G1 committed (lib + app; graph revision = commit, D39)\n");
    reconcile(&g1);

    // ---- G2：app v2 → 增量 reconciliation ----
    let g2 = commit_graph(hpa, &[(KEY_LIB, pkg_lib), (KEY_APP, pkg_app2)]);
    putstr("[sos-services] service-assembler: assembly graph G2 committed (app -> v2)\n");
    reconcile(&g2);

    // ---- G3：撤 lib → app 先停、lib 后回收（D40①）----
    let g3 = commit_graph(hpa, &[(KEY_APP, pkg_app2)]);
    putstr("[sos-services] service-assembler: assembly graph G3 committed (lib removed)\n");
    reconcile(&g3);

    // ---- G4：badpkg（依赖 miss）→ L-Raise ----
    let g4 = commit_graph(hpa, &[(KEY_APP, pkg_app2), (KEY_BADK, pkg_bad)]);
    putstr("[sos-services] service-assembler: assembly graph G4 committed (badpkg added, d key unresolved)\n");
    reconcile(&g4);

    // ---- G5：cli（依赖 stor）→ E12 系统级优先 ----
    let g5 = commit_graph(
        hpa,
        &[(KEY_APP, pkg_app2), (KEY_BADK, pkg_bad), (KEY_CLI, pkg_cli)],
    );
    putstr(
        "[sos-services] service-assembler: assembly graph G5 committed (cli added, d key stor)\n",
    );
    reconcile(&g5);

    // ---- 收敛：静止状态 ≡ 从零装配 ----
    convergence_check();

    putstr("[sos-services] F1 OK: D43 pm exit protocol + D42 unified keyspace + D39 assembly graph + incremental reconciliation + L-Raise + E12 system-provider-first verified\n");
}

/// 退出级联（D43 全序列证据在 pm 侧）：
/// ① **J prep（Task J D48）**：提交 hello 包内容与崩溃 app 内容到 store
///   （彼时 store 仍在正常 recv 循环服务 commit）——launch 的 checkout 源；
/// ② store 先退（其退出流程会向本进程发 withdraw 通知——本进程是 stor 的
///   运行时依赖者，E12 绑定边）→ ③ 本进程撤出绑定并 ack（依赖者先撤）；
///   **withdraw 等待期间服务 pm 的 CMD_LAUNCH**（J 场景的 shell 相位在
///   store 批准等待期间运行——launch 是此时唯一活跃命令）→ ④ F1 terminal
///   给 IPC-REG（其 shutdown MM 后走 pm 协议）→ ⑤ 本进程 exit_request
///   （pm 流程：注销 CLI 条目 → MM 回收区块 → 批准 → 内核 exit）。
fn shutdown_cascade() -> ! {
    j_prep();
    putstr("[sos-services] service-assembler: shutdown cascade — service-store first (provider exit protocol, D43)\n");
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_SHUTDOWN;
    let err = syscall::ipc_send(ST_PID, req);
    putstr("[sos-services] service-assembler: shutdown sent to service-store (pid 6), err ");
    putdec(err as usize);
    putstr("\n");
    cascade_service_loop()
}

/// Task K（NORMAL）：go 后进入服务主循环——不跑装配场景、不向 store 发
/// shutdown（NORMAL 关断级联由 pm 驱动）。j_prep 提交 launch 内容后
/// **释放数据区块**（revision 已存静态、handle_launch 不经 BLOCK_VA；
/// NORMAL 区块池稳态 7/8，run hello 的 app 区块需要池余量——见 service_pm
/// normal_boot 头注释）并进入与 VERIFY shutdown_cascade 共用的等待循环
/// （CMD_LAUNCH 服务 + store 退出级联的 withdraw 处理 + F1 terminal 链收口）。
fn normal_service_loop() -> ! {
    putstr("[sos-services] service-assembler: NORMAL mode — service main loop (CMD_LAUNCH for shell run; no F1 assembly scenario)\n");
    j_prep();
    // NORMAL：数据区块归还池（内容已在 store 对象内、revision 已存静态）。
    let hpa = scratch_hpa();
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_FREE;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    let err = syscall::ipc_send(MM_PID, req);
    if !quiet() {
        putstr("[sos-services] service-assembler: NORMAL data block free (HPA ");
        puthex(hpa);
        putstr(") -> err ");
        putdec(err as usize);
        putstr(" — pool room for run-hello app block\n");
    }
    if err != Error::Success {
        putstr(
            "[sos-services] service-assembler: PANIC: NORMAL data block free send failed, spin\n",
        );
        loop {}
    }
    // 等 free 回复（loop-until-match：只认 sender==MM 且 payload[0]==
    // CMD_FREE——NORMAL 下汇编器是唯一等待者，防御性判别防串扰）。
    loop {
        let reply = recv_reply();
        if reply.sender as usize == MM_PID && reply.payload[0] == CMD_FREE {
            let reply_err = u32::from_le_bytes([
                reply.payload[4],
                reply.payload[5],
                reply.payload[6],
                reply.payload[7],
            ]);
            if reply_err != 0 {
                putstr(
                    "[sos-services] service-assembler: PANIC: NORMAL data block free failed err ",
                );
                putdec(reply_err as usize);
                putstr(", spin\n");
                loop {}
            }
            break;
        }
        if !quiet() {
            putstr("[sos-services] service-assembler: unexpected message during NORMAL free wait (payload[0]=");
            putdec(reply.payload[0] as usize);
            putstr(") — ignored\n");
        }
    }
    // SAFETY：单 hart 顺序执行。
    unsafe { *SCRATCH_HPA.0.get() = 0 };
    // 通知 pm：j_prep 已提交且数据块已归还。pm 据此才进入 shell 相位
    // （shell GO 之后才会接输入；提前 GO 会与本函数抢池）。
    let ack = unsafe { &mut *SEND.0.get() };
    *ack = Message::new();
    ack.payload[0..4].copy_from_slice(&MAGIC_PREP_READY.to_le_bytes());
    let aerr = syscall::ipc_send(PM_PID, ack);
    if aerr != Error::Success {
        putstr("[sos-services] service-assembler: PANIC: NORMAL prep-ready send failed, spin\n");
        loop {}
    }
    cascade_service_loop()
}

/// 等待循环公共段（shutdown_cascade 与 normal_service_loop 共用，禁止
/// 复制第二套）：等 pm 的 withdraw 通知（store 退出流程步 ②：依赖者撤出）。
/// **Task J（D48）**：等待期间服务 pm 的 CMD_LAUNCH（shell 相位的 `run`
/// 命令——pm 分配区块后经本命令 checkout 物化 + process_create）。
/// withdraw ack 后发 F1 terminal → IPC-REG（其 shutdown MM 后走 pm 协议）→
/// 本进程 exit_request → 批准 → 内核 exit（pm 流程末步）。
fn cascade_service_loop() -> ! {
    loop {
        // launch 会嵌套等待 store 回包并复用 RECV；先取得本次请求的
        // owned 值，结束静态槽借用后才进入任何 handler。
        let msg = {
            let recv = unsafe { &mut *RECV.0.get() };
            if syscall::ipc_recv(recv) != Error::Success {
                continue;
            }
            *recv
        };
        if msg.payload[0..4] == MAGIC_WITHDRAW.to_le_bytes() {
            let provider = u32::from_le_bytes([
                msg.payload[4],
                msg.payload[5],
                msg.payload[6],
                msg.payload[7],
            ]) as usize;
            if provider == ST_PID {
                // 撤出：解绑指向该提供者的全部绑定（committed view 运行时依赖边）。
                withdraw_bindings(provider);
                let ack = unsafe { &mut *SEND.0.get() };
                *ack = Message::new();
                ack.payload[0..4].copy_from_slice(&MAGIC_WITHDRAW_ACK.to_le_bytes());
                ack.payload[4..8].copy_from_slice(&(provider as u32).to_le_bytes());
                let ack_err = syscall::ipc_send(PM_PID, ack);
                if !quiet() {
                    putstr(
                        "[sos-services] service-assembler: withdraw ack sent to service-pm, err ",
                    );
                    putdec(ack_err as usize);
                    putstr("\n");
                }
                break;
            }
        }
        if msg.payload[0] == CMD_LAUNCH && msg.sender as usize == PM_PID {
            // Task J（D48）：launch——store checkout 物化到区块 + process_create。
            handle_launch(&msg);
        }
    }

    // F1 terminal → IPC-REG（其 shutdown MM 后走 pm 协议；MM 退出前本进程
    // 已完成 exit——pm 队列 FIFO 保证顺序：本进程 exit_request 先于 MM）。
    let sig = unsafe { &mut *SEND.0.get() };
    *sig = Message::new();
    sig.payload[0..4].copy_from_slice(&MAGIC_F1_TERMINAL.to_le_bytes());
    let err = syscall::ipc_send(IP_PID, sig);
    if !quiet() {
        putstr("[sos-services] service-assembler: F1 terminal sent to IPC-REG (pid 3), err ");
        putdec(err as usize);
        putstr("\n");
    }

    // 本进程 exit_request（pm 流程末步 = 批准后的内核 exit）。
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_EXIT_REQUEST;
    let err = syscall::ipc_send(PM_PID, req);
    if !quiet() {
        putstr("[sos-services] service-assembler: exit_request sent to service-pm (pid 1), err ");
        putdec(err as usize);
        putstr("\n");
    }
    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        let err = syscall::ipc_recv(msg);
        // 批准判别含 sender==pm（防御性加固）。
        if err == Error::Success
            && msg.sender as usize == PM_PID
            && msg.payload[0] == CMD_EXIT_REQUEST
        {
            break;
        }
    }
    if !quiet() {
        putstr("[sos-services] service-assembler: exit granted by service-pm — kernel exit (pm protocol final step)\n");
    }
    syscall::process_exit();
}

// ---------------------------------------------------------------------------
// Task J（D48）：launch 的包内容准备（j_prep）与 launch 命令实现。
// ---------------------------------------------------------------------------

/// J prep：把三个「包内容」提交到 store（彼时 store 仍正常服务 commit）——
/// ① hello app：no_std 平铺二进制（QEMU loader 装入共享包 cache 区
/// 0x89800000，run.sh；本进程经内核共享中间表的 U=1 R 只读映射直读——
/// D46 数据路径同款）→ ② 崩溃 app：64 零字节（全 unimp——首指令非法指令
/// → F1b 死亡转换接管）→ ③ **M1（D52）echo 命令 app**：平铺二进制由
/// run.sh 装入 RAM disk 0x8A400000，本进程经内核共享中间表 U=1 RW 直读
/// 提交（HELLO 同款「装配期装入、运行期直读提交」路径）。三 revision 存
/// 静态，launch 时按 which 选用。
fn j_prep() {
    let hpa = scratch_hpa();
    // ① hello 包内容（固定 HELLO_LEN = 32KiB：flat 镜像 + 尾部零填充；
    // cache RAM 上电清零、无其它写入方；run.sh 前置校验镜像 < 32KiB）。
    // SAFETY：cache 区经内核共享中间表 U=1 R 映射（全部 VU 进程可读）；
    // 内容区块由 MM 映射进本进程根（R|W）。
    unsafe {
        core::ptr::copy_nonoverlapping(HELLO_CACHE_VA as *const u8, BLOCK_VA as *mut u8, HELLO_LEN);
    }
    let hello_rev = match store_commit(hpa, HELLO_LEN) {
        Some(rev) => rev,
        None => {
            putstr("[sos-services] service-assembler: J prep FAIL (hello commit)\n");
            loop {}
        }
    };
    // SAFETY：单 hart 顺序执行。
    unsafe { *HELLO_REV.0.get() = hello_rev };

    // ② 崩溃 app 内容（64 零字节 = 全 unimp 指令）。
    // SAFETY：内容区块已映射本进程（R|W）。
    unsafe {
        for i in 0..CRASH_LEN {
            ((BLOCK_VA + i) as *mut u8).write(0);
        }
    }
    let crash_rev = match store_commit(hpa, CRASH_LEN) {
        Some(rev) => rev,
        None => {
            putstr("[sos-services] service-assembler: J prep FAIL (crash commit)\n");
            loop {}
        }
    };
    // SAFETY：单 hart 顺序执行。
    unsafe { *CRASH_REV.0.get() = crash_rev };

    // ③ **M1（D52）**：echo 命令 app 内容（固定 ECHO_LEN = 64KiB：flat
    // 镜像 + 尾部零填充；RAM disk 0x8A400000——run.sh 装配期装入；本进程
    // 经内核共享中间表 U=1 RW 直读提交——HELLO 同款包内容路径（cache 区
    // → RAM disk 区，同为装配期装入、运行期直读的包内容数据面）。run.sh
    // 前置校验镜像 < 64KiB。volatile 逐字节（跨映射面 O2 纪律，同 pm
    // vfs_materialize）。
    // SAFETY：RAM disk 区经内核共享中间表 U=1 RW 映射（全部 VU 进程）；
    // 内容区块由 MM 映射进本进程根（R|W）。
    unsafe {
        for i in 0..ECHO_LEN {
            let b = core::ptr::read_volatile((ECHO_RAMDISK_VA + i) as *const u8);
            core::ptr::write_volatile((BLOCK_VA + i) as *mut u8, b);
        }
    }
    let echo_rev = match store_commit(hpa, ECHO_LEN) {
        Some(rev) => rev,
        None => {
            putstr("[sos-services] service-assembler: J prep FAIL (echo commit)\n");
            loop {}
        }
    };
    // SAFETY：单 hart 顺序执行。
    unsafe { *ECHO_REV.0.get() = echo_rev };

    if !quiet() {
        putstr("[sos-services] service-assembler: J prep: hello content committed (");
        putdec(HELLO_LEN);
        putstr(" bytes) + crash blob committed (");
        putdec(CRASH_LEN);
        putstr(" bytes) — package contents in service-store, launch-ready (D48)\n");
    }
    if !quiet() {
        putstr("[sos-services] service-assembler: J prep: echo content committed (");
        putdec(ECHO_LEN);
        putstr(" bytes) from RAM disk 0x8A400000 — M1 argv ABI command app (D52)\n");
    }
}

/// Task J（D48）：launch——store checkout 物化到空闲 MM 区块（区块由 pm
/// 分配、owner=pm；revision 写入区块 offset 0 后 checkout 物化同一区块）
/// → process_create(VA 0x40000000) → 回复 pid（给 pm，pm 转发 shell）。
/// 复用 D46 已打通的「运行期从存储装载程序」路径（区块 → process_create）。
fn handle_launch(msg: &Message) {
    // msg 借用的是主循环的 owned 请求；checkout 的 recv_reply() 可安全
    // 复用静态 RECV。sender/参数仍来自同一次接收，不从回包重取。
    let sender = msg.sender as usize;
    let which = msg.payload[1];
    let hpa = u64::from_le_bytes([
        msg.payload[4],
        msg.payload[5],
        msg.payload[6],
        msg.payload[7],
        msg.payload[8],
        msg.payload[9],
        msg.payload[10],
        msg.payload[11],
    ]) as usize;
    let size = u32::from_le_bytes([
        msg.payload[12],
        msg.payload[13],
        msg.payload[14],
        msg.payload[15],
    ]) as usize;
    let (rev, expect_len) = if which == WHICH_HELLO {
        // SAFETY：单 hart 顺序执行。
        (unsafe { *HELLO_REV.0.get() }, HELLO_LEN)
    } else if which == WHICH_CRASH {
        // SAFETY：单 hart 顺序执行。
        (unsafe { *CRASH_REV.0.get() }, CRASH_LEN)
    } else if which == WHICH_ECHO {
        // SAFETY：单 hart 顺序执行。
        (unsafe { *ECHO_REV.0.get() }, ECHO_LEN)
    } else {
        putstr("[sos-services] service-assembler: J launch: unknown which ");
        putdec(which as usize);
        putstr(" — reply InvalidArg\n");
        launch_reply(sender, Error::InvalidArg, 0);
        return;
    };
    if !quiet() {
        putstr("[sos-services] service-assembler: J launch: ");
        putstr(if which == WHICH_HELLO {
            "hello"
        } else if which == WHICH_CRASH {
            "crash"
        } else {
            "echo"
        });
        putstr(" — checkout rev -> block ");
        puthex(hpa);
        putstr(" -> process_create(VA 0x40000000), size ");
        putdec(size);
        putstr("\n");
    }

    // 把区块 HPA 映射进本进程根（内核 map_block 原语——几何校验即可，
    // 区块所有权在 MM 服务账本，本路径为 J 场景数据面）→ 写 revision
    // 到区块 offset 0（store checkout 从请求 HPA 的 offset 0 读 revision）。
    let merr = syscall::map_block(ASM_PID, APP_VA_ASM, hpa, PERM_RW);
    if merr != Error::Success {
        putstr("[sos-services] service-assembler: J launch FAIL (map_block err ");
        putdec(merr as usize);
        putstr(")\n");
        launch_reply(sender, merr, 0);
        return;
    }
    // SAFETY：APP_VA_ASM 已映射该区块（R|W）。
    unsafe {
        core::ptr::copy_nonoverlapping(rev.as_ptr(), APP_VA_ASM as *mut u8, 32);
    }

    // store checkout（区块 HPA）：store 读 revision → 物化内容写回同一区块。
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_CHECKOUT;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    let err = syscall::ipc_send(ST_PID, req);
    if err != Error::Success {
        putstr("[sos-services] service-assembler: J launch checkout send failed err ");
        putdec(err as usize);
        putstr("\n");
        syscall::unmap_block(ASM_PID, APP_VA_ASM);
        launch_reply(sender, err, 0);
        return;
    }
    let reply = recv_reply();
    let reply_err = u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]);
    let len = u64::from_le_bytes([
        reply.payload[8],
        reply.payload[9],
        reply.payload[10],
        reply.payload[11],
        reply.payload[12],
        reply.payload[13],
        reply.payload[14],
        reply.payload[15],
    ]) as usize;
    if reply_err != ERR_SUCCESS || len != expect_len {
        putstr("[sos-services] service-assembler: J launch checkout FAIL (err ");
        putdec(reply_err as usize);
        putstr(", len ");
        putdec(len);
        putstr(") — spin (scenario premise)\n");
        loop {}
    }
    syscall::unmap_block(ASM_PID, APP_VA_ASM);

    // process_create：区块 HPA 为镜像源（内核 guest 区域 → RWX），
    // VA 0x40000000——D48 的「包内容 = 真实可执行平铺二进制」运行路径。
    let (cerr, pid) = syscall::process_create(hpa, size, 0x4000_0000);
    if !quiet() {
        putstr("[sos-services] service-assembler: J launch: process_create -> pid ");
        putdec(pid);
        putstr(", err ");
        putdec(cerr as usize);
        putstr("\n");
    }
    launch_reply(sender, cerr, pid);
}

/// launch 回复（pm → 转发 shell）：payload[0]=CMD_LAUNCH、[4..8]=err、
/// [8..16]=pid。
fn launch_reply(to: usize, err: Error, pid: usize) {
    let reply = unsafe { &mut *SEND.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_LAUNCH;
    reply.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&(pid as u64).to_le_bytes());
    let send_err = syscall::ipc_send(to, reply);
    if send_err != Error::Success {
        putstr("[sos-services] service-assembler: J launch reply send failed err ");
        putdec(send_err as usize);
        putstr("\n");
    }
}

/// 撤出指向某提供者 pid 的全部绑定（依赖者先撤，D40①）。
fn withdraw_bindings(provider: usize) {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let entries = &mut *ENTRIES.0.get();
        for e in entries.iter_mut() {
            if !e.present {
                continue;
            }
            for b in e.bind.iter_mut() {
                if b.used && b.kind == KIND_PROC && b.pid == provider {
                    putstr("[sos-services] service-assembler: withdraw: binding ");
                    puthex(b.d_key as usize);
                    putstr(" (system provider pid ");
                    putdec(provider);
                    putstr(") removed — provider exiting\n");
                    b.used = false;
                }
            }
        }
    }
}

/// reconcile（增量）：checkout 新图 → diff 条目表 →
/// ① 移除条目：依赖者先撤、提供者后回收；② 变更条目：仅该子树重装配；
/// ③ 新增条目：装载 + 注册 + 解析（失败 = L-Raise 回滚 + 记录 + 不重试）；
/// ④ 未动条目：真实跳过（不重新 checkout/注册/解析）。
fn reconcile(graph_rev: &[u8; 32]) {
    // An inactive entry keeps its descriptor after provider withdrawal. Test
    // availability before re_attach so a still-missing dependency does not
    // turn that state into an L-Raise failure.
    fn inactive_dependencies_ready(entry: &Entry) -> bool {
        entry.d_keys[..entry.d_count]
            .iter()
            .all(|key| entry.p_keys[..entry.p_count].contains(key) || reg_lookup(*key).0)
    }

    let hpa = scratch_hpa();
    let len = store_checkout(hpa, graph_rev);
    if len != GRAPH_TOTAL {
        putstr("[sos-services] service-assembler: reconcile FAIL (graph checkout len)\n");
        loop {}
    }
    // 解析新图条目列表
    let count = rd_u32(GRAPH_OFF_COUNT) as usize;
    if rd_u32(GRAPH_OFF_MAGIC) != GRAPH_MAGIC || count > MAX_ENTRIES {
        putstr("[sos-services] service-assembler: reconcile FAIL (graph malformed)\n");
        loop {}
    }
    let mut new_names = [0u32; MAX_ENTRIES];
    let mut new_revs = [[0u8; 32]; MAX_ENTRIES];
    for i in 0..count {
        let off = GRAPH_OFF_ENTRIES + i * GRAPH_ENTRY_SIZE;
        new_names[i] = rd_u32(off);
        let mut rev = [0u8; 32];
        // SAFETY：区块已映射本进程（R|W）。
        unsafe {
            core::ptr::copy_nonoverlapping((BLOCK_VA + off + 4) as *const u8, rev.as_mut_ptr(), 32);
        }
        new_revs[i] = rev;
    }

    // Validate every new package before withdrawing any effect from the old
    // graph. The scratch block is reused by checkout, so retain the bounded
    // descriptors here rather than reading graph bytes again after preflight.
    let mut prepared = [EMPTY_ENTRY; MAX_ENTRIES];
    for i in 0..count {
        if new_names[..i].contains(&new_names[i]) {
            putstr("[sos-services] service-assembler: reconcile REJECT (duplicate entry name)\n");
            return;
        }
        let prior = unsafe {
            (&*ENTRIES.0.get())
                .iter()
                .find(|e| e.present && e.name == new_names[i])
        };
        if let Some(e) = prior.filter(|e| e.pkg_rev == new_revs[i]) {
            prepared[i] = *e;
        } else {
            let mut candidate = EMPTY_ENTRY;
            candidate.name = new_names[i];
            candidate.pkg_rev = new_revs[i];
            candidate.realm = REALM_DEFAULT;
            candidate.present = true;
            if !unsafe { load_pkg(hpa, &mut candidate) } {
                putstr("[sos-services] service-assembler: reconcile REJECT (package preflight)\n");
                return;
            }
            prepared[i] = candidate;
        }
        for p in 0..prepared[i].p_count {
            let key = prepared[i].p_keys[p];
            if prepared[i].p_keys[..p].contains(&key)
                || prepared[..i]
                    .iter()
                    .any(|e| e.p_keys[..e.p_count].contains(&key))
            {
                putstr(
                    "[sos-services] service-assembler: reconcile REJECT (duplicate provider key)\n",
                );
                return;
            }
        }
    }

    // ① 移除：旧图有、新图无
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let entries = &mut *ENTRIES.0.get();
        for i in 0..MAX_ENTRIES {
            let e = entries[i];
            if e.present && !new_names[..count].contains(&e.name) {
                remove_entry(entries, i);
            }
        }
    }

    // Freeze every old binding affected by a revision replacement before any
    // provider key is withdrawn. A dependent may occur before its provider in
    // the new graph, so per-entry teardown would lose its old reverse edge.
    let affected = unsafe {
        let entries = &mut *ENTRIES.0.get();
        let mut roots = [false; MAX_ENTRIES];
        for i in 0..count {
            if let Some(idx) = entries
                .iter()
                .position(|e| e.present && e.name == new_names[i])
            {
                roots[idx] = entries[idx].pkg_rev != new_revs[i];
            }
        }
        let affected = dependent_closure(entries, roots);
        for i in 0..MAX_ENTRIES {
            if !affected[i] {
                continue;
            }
            if !roots[i] {
                putstr("[sos-services] service-assembler: withdraw: entry ");
                put_tag(entries[i].name);
                putstr(" stopped (dependent of replaced provider)\n");
                entries[i].inactive = true;
            }
            for b in entries[i].bind.iter_mut() {
                *b = EMPTY_BINDING;
            }
        }
        for i in 0..MAX_ENTRIES {
            if !affected[i] {
                continue;
            }
            for p in 0..entries[i].p_count {
                if entries[i].reg[p] {
                    if !reg_dereg_asm(entries[i].p_keys[p]) {
                        putstr("[sos-services] service-assembler: reconcile FAIL (old provider key deregister)\n");
                        loop {}
                    }
                    entries[i].reg[p] = false;
                }
            }
        }
        affected
    };

    // ②/③ 变更、受影响消费者与新增按新图顺序装配；无关条目仍跳过。
    let mut untouched = [0u32; MAX_ENTRIES];
    let mut untouched_count = 0usize;
    for i in 0..count {
        let name = new_names[i];
        let rev = new_revs[i];
        // SAFETY：单 hart 顺序执行。
        unsafe {
            let entries = &mut *ENTRIES.0.get();
            match entries.iter().position(|e| e.present && e.name == name) {
                Some(idx) if entries[idx].pkg_rev == rev && entries[idx].failed => {
                    // L-Raise records failure for this revision; a dependency
                    // appearing later does not retry it without a new revision.
                    untouched[untouched_count] = name;
                    untouched_count += 1;
                }
                Some(idx)
                    if entries[idx].pkg_rev == rev && !affected[idx] && !entries[idx].inactive =>
                {
                    // 未动：真实跳过（不 checkout、不注册、不解析）
                    untouched[untouched_count] = name;
                    untouched_count += 1;
                }
                Some(idx)
                    if entries[idx].pkg_rev == rev
                        && entries[idx].inactive
                        && !inactive_dependencies_ready(&prepared[i]) =>
                {
                    // Removal may have erased the old reverse edge before the
                    // replacement closure. Keep this consumer inactive until
                    // its descriptor can resolve in an explicit graph update;
                    // re_attach would otherwise turn absence into L-Raise.
                }
                Some(idx) => {
                    // 旧绑定和注册已整体撤出；发布已验证的新 descriptor。
                    entries[idx] = prepared[i];
                    entries[idx].reg = [false; MAX_KEYS];
                    entries[idx].bind = [EMPTY_BINDING; MAX_KEYS];
                    entries[idx].failed = false;
                    entries[idx].inactive = false;
                    let n = re_attach(entries, idx);
                    putstr("[sos-services] service-assembler: reconcile: subtree [entry ");
                    put_tag(name);
                    putstr("] re-assembled (");
                    putdec(n);
                    putstr(" bindings), rest untouched");
                    if untouched_count > 0 {
                        putstr(" (");
                        for t in 0..untouched_count {
                            if t > 0 {
                                putstr(", ");
                            }
                            put_tag(untouched[t]);
                        }
                        putstr(")");
                    }
                    putstr("\n");
                }
                None => {
                    // 新增：装载 + 注册 + 解析（L-Raise）
                    let idx = entries
                        .iter()
                        .position(|e| !e.present)
                        .unwrap_or(MAX_ENTRIES);
                    if idx >= MAX_ENTRIES {
                        putstr(
                            "[sos-services] service-assembler: reconcile FAIL (entry table full)\n",
                        );
                        loop {}
                    }
                    entries[idx] = prepared[i];
                    if re_attach(entries, idx) == usize::MAX {
                        // L-Raise 已在 re_attach 内完成（回滚 + 记录）
                        putstr("[sos-services] service-assembler: reconcile: added entry ");
                        put_tag(name);
                        putstr(" failed (L-Raise), remaining entries continued\n");
                    } else {
                        putstr("[sos-services] service-assembler: assemble: entry ");
                        put_tag(name);
                        putstr(" attached (");
                        putdec(entries[idx].bind.iter().filter(|b| b.used).count());
                        putstr(" bindings)\n");
                    }
                }
            }
        }
    }
}

/// 注册已通过装载准入的 p 键并解析 d 键。成功返回绑定数；失败返回
/// usize::MAX 并完成 L-Raise（回滚已注册 p 键 + 失败记录 + 不自动重试）。
fn re_attach(entries: &mut [Entry; MAX_ENTRIES], idx: usize) -> usize {
    // 注册 p 键（效应建立）
    for i in 0..entries[idx].p_count {
        let key = entries[idx].p_keys[i];
        if !reg_register_asm(key) {
            putstr("[sos-services] service-assembler: entry ");
            put_tag(entries[idx].name);
            putstr(": FAILED — provider key registration error\n");
            // SAFETY：单 hart 顺序执行。
            unsafe { l_raise(entries, idx) };
            return usize::MAX;
        }
        entries[idx].reg[i] = true;
    }
    // 解析 d 键（统一键空间：注册表先查）
    for i in 0..entries[idx].d_count {
        let key = entries[idx].d_keys[i];
        let (hit, pid, kind) = reg_lookup(key);
        if !hit {
            putstr("[sos-services] service-assembler: entry ");
            put_tag(entries[idx].name);
            putstr(": FAILED — dependency ");
            puthex(key as usize);
            putstr(" unresolved (not registered)\n");
            // SAFETY：单 hart 顺序执行。
            unsafe { l_raise(entries, idx) };
            return usize::MAX;
        }
        if kind == KIND_PROC {
            // 系统级优先（E12）：命中进程 provider——先查注册表 provider
            // （系统级），未命中才走图内绑定（asm 条目）；命中时记依赖边。
            entries[idx].bind[i] = Binding {
                d_key: key,
                kind: KIND_PROC,
                pid,
                provider: 0,
                used: true,
            };
            let _ = reg_bind_dep(key, ASM_PID);
            putstr("[sos-services] service-assembler: resolve: key ");
            puthex(key as usize);
            putstr(" -> system provider (E12)\n");
        } else {
            // 图内绑定（装配器条目 provider）
            let provider = provider_name_of(entries, key);
            entries[idx].bind[i] = Binding {
                d_key: key,
                kind: KIND_ASM_ENTRY,
                pid,
                provider,
                used: true,
            };
            putstr("[sos-services] service-assembler: bind ");
            put_tag(entries[idx].name);
            putstr(".d[");
            putdec(i);
            putstr("] ");
            puthex(key as usize);
            putstr(" -> entry ");
            put_tag(provider);
            putstr(" (graph provider)\n");
        }
    }
    entries[idx].failed = false;
    entries[idx].inactive = false;
    entries[idx].bind.iter().filter(|b| b.used).count()
}

/// 装载包描述符（checkout → 解析 d/p/内容 revision → checkout 内容校验）。
unsafe fn load_pkg(hpa: usize, e: &mut Entry) -> bool {
    let len = store_checkout(hpa, &e.pkg_rev);
    if len != PKG_TOTAL || rd_u32(PKG_OFF_MAGIC) != PKG_MAGIC {
        putstr("[sos-services] service-assembler: entry ");
        put_tag(e.name);
        putstr(": package checkout FAIL (revision unreachable)\n");
        return false;
    }
    let d_count = rd_u32(PKG_OFF_D_COUNT) as usize;
    let p_count = rd_u32(PKG_OFF_P_COUNT) as usize;
    if d_count > MAX_KEYS || p_count > MAX_KEYS {
        return false;
    }
    e.d_count = d_count;
    e.p_count = p_count;
    for i in 0..MAX_KEYS {
        e.d_keys[i] = 0;
        e.p_keys[i] = 0;
        e.reg[i] = false;
        e.bind[i] = EMPTY_BINDING;
    }
    for i in 0..d_count {
        e.d_keys[i] = rd_u32(PKG_OFF_D_KEYS + i * 4);
    }
    for i in 0..p_count {
        e.p_keys[i] = rd_u32(PKG_OFF_P_KEYS + i * 4);
    }
    // 内容 revision 可达性（装配语义：包内容 = store 对象）
    let mut code_rev = [0u8; 32];
    unsafe {
        core::ptr::copy_nonoverlapping(
            (BLOCK_VA + PKG_OFF_CODE_REV) as *const u8,
            code_rev.as_mut_ptr(),
            32,
        );
    }
    let clen = store_checkout(hpa, &code_rev);
    if clen < CODE_LEN || rd_u32(0) != CODE_MAGIC {
        putstr("[sos-services] service-assembler: entry ");
        put_tag(e.name);
        putstr(": content revision FAIL (not found)\n");
        return false;
    }
    putstr("[sos-services] service-assembler: entry ");
    put_tag(e.name);
    putstr(": package loaded (p ");
    putdec(e.p_count);
    putstr(" keys, d ");
    putdec(e.d_count);
    putstr(" keys, content revision reachable)\n");
    true
}

/// L-Raise（D40②）：回滚该条目已装效应（注销已注册 p 键）→ 失败记录在
/// 条目（failed=true，后续 reconcile 不重试）。回滚日志行由本函数打出
/// （FAILED 行由 re_attach 打出，两行组成 L-Raise 证据）。
unsafe fn l_raise(entries: &mut [Entry; MAX_ENTRIES], idx: usize) {
    let e = &mut entries[idx];
    let mut rolled = 0usize;
    for i in 0..e.p_count {
        if e.reg[i] {
            if !reg_dereg_asm(e.p_keys[i]) {
                putstr("[sos-services] service-assembler: L-Raise FAIL (new provider key deregister)\n");
                loop {}
            }
            e.reg[i] = false;
            rolled += 1;
        }
    }
    for b in e.bind.iter_mut() {
        *b = EMPTY_BINDING;
    }
    e.failed = true;
    e.inactive = false;
    putstr("[sos-services] service-assembler: entry ");
    put_tag(e.name);
    putstr(": rolled back (");
    putdec(rolled);
    putstr(" provider key(s) uninstalled), no auto-retry\n");
}

/// 从旧存活绑定求任意根集合的反向依赖闭包。替换和移除均须先固定旧边。
fn dependent_closure(
    entries: &[Entry; MAX_ENTRIES],
    mut affected: [bool; MAX_ENTRIES],
) -> [bool; MAX_ENTRIES] {
    // 图内条目均由本进程持有，不能用 binding.pid 判别 provider。有限表上的
    // 反向可达扫描也覆盖共享依赖和环；每轮至少增加一个槽位，否则终止。
    loop {
        let mut grew = false;
        for i in 0..MAX_ENTRIES {
            if !entries[i].present || affected[i] {
                continue;
            }
            if entries[i].bind.iter().any(|b| {
                b.used
                    && b.kind == KIND_ASM_ENTRY
                    && (0..MAX_ENTRIES).any(|provider| {
                        affected[provider]
                            && entries[provider].present
                            && entries[provider].name == b.provider
                    })
            }) {
                affected[i] = true;
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    affected
}

/// 移除条目（D40① 顺序）：从现有绑定求传递依赖闭包，先停用全部依赖者并
/// 撤绑定，再注销其 p 键，最后回收被移除条目的 p 键。
unsafe fn remove_entry(entries: &mut [Entry; MAX_ENTRIES], idx: usize) {
    let name = entries[idx].name;
    let mut roots = [false; MAX_ENTRIES];
    roots[idx] = true;
    let affected = dependent_closure(entries, roots);

    // ① 所有受影响依赖者先停止提供并撤销全部绑定，再注销任一 provider 键。
    for i in 0..MAX_ENTRIES {
        if i == idx || !affected[i] {
            continue;
        }
        let dep_name = entries[i].name;
        putstr("[sos-services] service-assembler: withdraw: entry ");
        put_tag(dep_name);
        putstr(" stopped (dependent of ");
        put_tag(name);
        putstr(" removed)\n");
        entries[i].inactive = true;
        for b in entries[i].bind.iter_mut() {
            *b = EMPTY_BINDING;
        }
    }
    for i in 0..MAX_ENTRIES {
        if i == idx || !affected[i] {
            continue;
        }
        for p in 0..entries[i].p_count {
            if entries[i].reg[p] {
                let _ = reg_dereg_asm(entries[i].p_keys[p]);
                entries[i].reg[p] = false;
                putstr("[sos-services] service-assembler: entry ");
                put_tag(entries[i].name);
                putstr(": provider key ");
                puthex(entries[i].p_keys[p] as usize);
                putstr(" deregistered (inactive)\n");
            }
        }
    }
    // ② 提供者后回收
    for p in 0..entries[idx].p_count {
        if entries[idx].reg[p] {
            let _ = reg_dereg_asm(entries[idx].p_keys[p]);
            entries[idx].reg[p] = false;
        }
    }
    putstr("[sos-services] service-assembler: entry ");
    put_tag(name);
    putstr(": reclaimed (provider key(s) deregistered)\n");
    entries[idx] = EMPTY_ENTRY;
}

/// 收敛检查（Cordis 收敛定理的 POC 形式）：对当前图**从零重新解析**
/// （纯函数：d 键 → 注册表 lookup）与活绑定表逐项比对，键空间状态
/// （存活键命中 / 死亡键 NotFound）与从零装配的预期一致才打印证据行。
/// #[inline(never)]：本函数体量大、与 f1_scenario 全量内联后 O3 在
/// riscv64 上的合并代码块出现寄存器活跃域错误（实测：收敛段随机地址
/// 读取崩溃，O2 无此问题）——独立函数边界消除该合并面。
#[inline(never)]
fn convergence_check() {
    let mut ok = true;
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let entries = &*ENTRIES.0.get();
        let mut present = 0usize;
        let mut active = 0usize;
        let mut inactive = 0usize;
        let mut failed = 0usize;
        let mut bindings = 0usize;
        for e in entries.iter() {
            if !e.present {
                continue;
            }
            present += 1;
            if e.failed {
                failed += 1;
                continue;
            }
            if e.inactive {
                inactive += 1;
            } else {
                active += 1;
            }
            // ① 从零重解析 d 键 → 与活绑定比对
            for i in 0..e.d_count {
                let (hit, pid, kind) = reg_lookup(e.d_keys[i]);
                let b = e.bind[i];
                let expected = if e.inactive { false } else { hit };
                if expected != b.used {
                    ok = false;
                    putstr("[sos-services] service-assembler: convergence FAIL (binding presence mismatch, entry ");
                    put_tag(e.name);
                    putstr(")\n");
                    continue;
                }
                if b.used {
                    bindings += 1;
                    if b.kind != kind || b.pid != pid {
                        ok = false;
                        putstr("[sos-services] service-assembler: convergence FAIL (binding target mismatch, entry ");
                        put_tag(e.name);
                        putstr(")\n");
                    }
                }
            }
            // ② 已注册 p 键集合与活跃状态一致
            for p in 0..e.p_count {
                let (hit, _, kind) = reg_lookup(e.p_keys[p]);
                let expect_registered = !e.failed && !e.inactive && e.reg[p];
                if hit != expect_registered || (hit && kind != KIND_ASM_ENTRY) {
                    ok = false;
                    putstr("[sos-services] service-assembler: convergence FAIL (provider key state mismatch, entry ");
                    put_tag(e.name);
                    putstr(")\n");
                }
            }
        }
        // ③ 键空间终态：死亡键 NotFound、存活键命中正确 provider
        for dead in [KEY_LIB, KEY_APP, KEY_BADK, KEY_MISS] {
            let (hit, _, _) = reg_lookup(dead);
            if hit {
                ok = false;
                putstr("[sos-services] service-assembler: convergence FAIL (dead key ");
                puthex(dead as usize);
                putstr(" still registered)\n");
            }
        }
        let (hit_cli, pid_cli, kind_cli) = reg_lookup(KEY_CLI);
        if !hit_cli || pid_cli != ASM_PID || kind_cli != KIND_ASM_ENTRY {
            ok = false;
            putstr("[sos-services] service-assembler: convergence FAIL (key cli state)\n");
        }
        let (hit_stor, pid_stor, kind_stor) = reg_lookup(NAME_STOR);
        if !hit_stor || pid_stor != ST_PID || kind_stor != KIND_PROC {
            ok = false;
            putstr("[sos-services] service-assembler: convergence FAIL (key stor state)\n");
        }
        putstr("[sos-services] service-assembler: converged: ");
        putdec(present);
        putstr(" entries (");
        putdec(active);
        putstr(" active, ");
        putdec(inactive);
        putstr(" inactive, ");
        putdec(failed);
        putstr(" failed), ");
        putdec(bindings);
        putstr(" bindings — registry state matches from-scratch assembly");
        if ok {
            putstr("\n");
        } else {
            putstr(" [MISMATCH]\n");
            loop {}
        }
    }
}

/// 图内 provider 名：该键所属的 present 条目的名字（asm 条目 owner 均为
/// 装配器，lookup 只回 pid——条目名由条目表给出）。
/// 注意：接受调用方的 entries 切片（不得在调用方持有 &mut entries 期间
/// 重新借用 ENTRIES 静态——同一数据活着的 &mut + & 是 UB，O3 noalias
/// 会误编译；F1 实测修正）。
fn provider_name_of(entries: &[Entry; MAX_ENTRIES], key: u32) -> u32 {
    for e in entries.iter() {
        if e.present && !e.failed && !e.inactive {
            for p in 0..e.p_count {
                if e.p_keys[p] == key && e.reg[p] {
                    return e.name;
                }
            }
        }
    }
    0
}

// ---------------------------------------------------------------------------
// 数据面与协议 helper
// ---------------------------------------------------------------------------

fn scratch_hpa() -> usize {
    // SAFETY：单 hart 顺序执行。
    unsafe { *SCRATCH_HPA.0.get() }
}

/// MM alloc（默认 VA 0x50000000）→ 区块 HPA。
fn mm_alloc() -> usize {
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_ALLOC;
    let err = syscall::ipc_send(MM_PID, req);
    if err != Error::Success {
        putstr("[sos-services] service-assembler: alloc send failed\n");
        loop {}
    }
    let reply = recv_reply();
    let reply_err = u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]);
    if reply_err != 0 {
        putstr("[sos-services] service-assembler: alloc FAIL\n");
        loop {}
    }
    u64::from_le_bytes([
        reply.payload[16],
        reply.payload[17],
        reply.payload[18],
        reply.payload[19],
        reply.payload[20],
        reply.payload[21],
        reply.payload[22],
        reply.payload[23],
    ]) as usize
}

/// store commit(hpa, len) → revision（store 写回区块 offset 0）。
fn store_commit(hpa: usize, len: usize) -> Option<[u8; 32]> {
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_COMMIT;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    req.payload[12..16].copy_from_slice(&(len as u32).to_le_bytes());
    let err = syscall::ipc_send(ST_PID, req);
    if err != Error::Success {
        putstr("[sos-services] service-assembler: commit send failed\n");
        loop {}
    }
    let reply = recv_reply();
    let reply_err = u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]);
    if reply_err != ERR_SUCCESS {
        putstr("[sos-services] service-assembler: commit FAIL err ");
        putdec(reply_err as usize);
        putstr("\n");
        return None;
    }
    // SAFETY：区块已映射本进程；store 已把 revision 写回 offset 0。
    let mut rev = [0u8; 32];
    unsafe {
        core::ptr::copy_nonoverlapping(BLOCK_VA as *const u8, rev.as_mut_ptr(), 32);
    }
    Some(rev)
}

/// store checkout(revision) → 内容长度（内容物化到区块 offset 0）。
fn store_checkout(hpa: usize, revision: &[u8; 32]) -> usize {
    // SAFETY：区块已映射本进程。
    unsafe {
        core::ptr::copy_nonoverlapping(revision.as_ptr(), BLOCK_VA as *mut u8, 32);
    }
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_CHECKOUT;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    let err = syscall::ipc_send(ST_PID, req);
    if err != Error::Success {
        putstr("[sos-services] service-assembler: checkout send failed\n");
        loop {}
    }
    let reply = recv_reply();
    let reply_err = u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]);
    if reply_err != ERR_SUCCESS {
        putstr("[sos-services] service-assembler: checkout FAIL err ");
        putdec(reply_err as usize);
        putstr("\n");
        return 0;
    }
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

/// IPC-REG：register-asm。
fn reg_register_asm(name: u32) -> bool {
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_REGISTER_ASM;
    req.payload[4..8].copy_from_slice(&name.to_le_bytes());
    send_and_check_err(IP_PID, CMD_REGISTER_ASM)
}

/// IPC-REG：dereg-asm。
fn reg_dereg_asm(name: u32) -> bool {
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_DEREG_ASM;
    req.payload[4..8].copy_from_slice(&name.to_le_bytes());
    send_and_check_err(IP_PID, CMD_DEREG_ASM)
}

/// IPC-REG：bind-dep（E12 运行时依赖边）。
fn reg_bind_dep(name: u32, dep: usize) -> bool {
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_BIND_DEP;
    req.payload[4..8].copy_from_slice(&name.to_le_bytes());
    req.payload[8..12].copy_from_slice(&(dep as u32).to_le_bytes());
    send_and_check_err(IP_PID, CMD_BIND_DEP)
}

/// IPC-REG：lookup → (hit, pid, kind)。
fn reg_lookup(name: u32) -> (bool, usize, u32) {
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_LOOKUP;
    req.payload[4..8].copy_from_slice(&name.to_le_bytes());
    let err = syscall::ipc_send(IP_PID, req);
    if err != Error::Success {
        return (false, 0, 0);
    }
    let reply = recv_reply();
    let reply_err = u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]);
    if reply_err != 0 {
        return (false, 0, 0);
    }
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
    let kind = u32::from_le_bytes([
        reply.payload[16],
        reply.payload[17],
        reply.payload[18],
        reply.payload[19],
    ]);
    (true, pid, kind)
}

/// 发送 + 等回复 + 校验 err==0（register/dereg/bind 通用）。
fn send_and_check_err(pid: usize, cmd: u8) -> bool {
    let req = unsafe { &*SEND.0.get() };
    let err = syscall::ipc_send(pid, req);
    if err != Error::Success {
        putstr("[sos-services] service-assembler: send cmd ");
        putdec(cmd as usize);
        putstr(" failed err ");
        putdec(err as usize);
        putstr("\n");
        return false;
    }
    let reply = recv_reply();
    let reply_err = u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]);
    if reply_err != 0 {
        putstr("[sos-services] service-assembler: cmd ");
        putdec(cmd as usize);
        putstr(" reply err ");
        putdec(reply_err as usize);
        putstr("\n");
        return false;
    }
    true
}

/// 等待并返回回复消息。
fn recv_reply() -> Message {
    let reply = unsafe { &mut *RECV.0.get() };
    let err = syscall::ipc_recv(reply);
    if err != Error::Success {
        putstr("[sos-services] service-assembler: reply recv failed err ");
        putdec(err as usize);
        putstr("\n");
        loop {}
    }
    *reply
}

/// commit 代码内容对象（64B：|CODE_MAGIC|label|零填充|）→ revision。
fn commit_blob(hpa: usize, label: u32) -> [u8; 32] {
    // SAFETY：区块已映射本进程（R|W）。
    unsafe {
        for i in 0..CODE_LEN {
            ((BLOCK_VA + i) as *mut u8).write(0);
        }
        wr_u32(0, CODE_MAGIC);
        wr_u32(4, label);
    }
    match store_commit(hpa, CODE_LEN) {
        Some(rev) => rev,
        None => {
            putstr("[sos-services] service-assembler: blob commit failed\n");
            loop {}
        }
    }
}

/// commit 包描述符（PKG_TOTAL 布局，见 asm_protocol）→ revision。
fn commit_pkg(hpa: usize, p_keys: &[u32], d_keys: &[u32], code_rev: &[u8; 32]) -> [u8; 32] {
    // SAFETY：区块已映射本进程（R|W）。
    unsafe {
        for i in 0..PKG_TOTAL {
            ((BLOCK_VA + i) as *mut u8).write(0);
        }
        wr_u32(PKG_OFF_MAGIC, PKG_MAGIC);
        wr_u32(PKG_OFF_D_COUNT, d_keys.len() as u32);
        for (i, k) in d_keys.iter().enumerate() {
            wr_u32(PKG_OFF_D_KEYS + i * 4, *k);
        }
        wr_u32(PKG_OFF_P_COUNT, p_keys.len() as u32);
        for (i, k) in p_keys.iter().enumerate() {
            wr_u32(PKG_OFF_P_KEYS + i * 4, *k);
        }
        wr_u32(PKG_OFF_CODE_LEN, CODE_LEN as u32);
        core::ptr::copy_nonoverlapping(
            code_rev.as_ptr(),
            (BLOCK_VA + PKG_OFF_CODE_REV) as *mut u8,
            32,
        );
    }
    match store_commit(hpa, PKG_TOTAL) {
        Some(rev) => rev,
        None => {
            putstr("[sos-services] service-assembler: pkg commit failed\n");
            loop {}
        }
    }
}

/// commit 装配图（GRAPH_TOTAL 布局）→ revision。
fn commit_graph(hpa: usize, entries: &[(u32, [u8; 32])]) -> [u8; 32] {
    // SAFETY：区块已映射本进程（R|W）。
    unsafe {
        for i in 0..GRAPH_TOTAL {
            ((BLOCK_VA + i) as *mut u8).write(0);
        }
        wr_u32(GRAPH_OFF_MAGIC, GRAPH_MAGIC);
        wr_u32(GRAPH_OFF_COUNT, entries.len() as u32);
        for (i, (name, rev)) in entries.iter().enumerate() {
            let off = GRAPH_OFF_ENTRIES + i * GRAPH_ENTRY_SIZE;
            wr_u32(off, *name);
            core::ptr::copy_nonoverlapping(rev.as_ptr(), (BLOCK_VA + off + 4) as *mut u8, 32);
            wr_u32(off + 36, REALM_DEFAULT);
        }
    }
    match store_commit(hpa, GRAPH_TOTAL) {
        Some(rev) => rev,
        None => {
            putstr("[sos-services] service-assembler: graph commit failed\n");
            loop {}
        }
    }
}

/// 读区块 u32（offset 4 对齐）。
fn rd_u32(off: usize) -> u32 {
    // SAFETY：区块已映射本进程。
    unsafe { ((BLOCK_VA + off) as *const u32).read() }
}

/// 写区块 u32（offset 4 对齐）。
unsafe fn wr_u32(off: usize, v: u32) {
    // SAFETY：调用方保证区块已映射（R|W）。
    unsafe { ((BLOCK_VA + off) as *mut u32).write(v) };
}

/// 打印 4 字节键标签（去尾随空格/零）。
fn put_tag(tag: u32) {
    let b = tag.to_le_bytes();
    let mut end = 4;
    while end > 0 && (b[end - 1] == b' ' || b[end - 1] == 0) {
        end -= 1;
    }
    for c in &b[..end] {
        syscall::putchar(*c);
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[sos-services] service-assembler PANIC: ");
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
