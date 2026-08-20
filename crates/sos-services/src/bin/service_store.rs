//! service-store —— lore 语义子集存储服务（Task E2b，well-known pid 6，D36）。
//!
//! VU 用户态进程：镜像 HPA 0x86200000（QEMU loader 装入，run.sh）、统一链接
//! VA 0x40000000、由 IPC-REG 经内核 process_create 原语创建（slot 6）。
//!
//! 职责（D36：E2a `Repo`/`StoreBackend` 直接使用，禁止重写哈希/链/去重）：
//! - boot：经真实 IPC 向 MM 申请 3 块 2MiB 区块（映射到自身 VA
//!   0x50000000/0x50200000/0x50400000，MM alloc 的 va 参数），包装为
//!   [`RamBackend`]（块内顺序对象布局 + 线性扫描，`StoreBackend` 真实语义：
//!   put 去重返回、stats 计数来自后端自身逻辑）。**F1 追加**：boot 完成后
//!   向 IPC-REG 注册自身为进程 provider「stor」（pid 6，D42 统一键空间；
//!   E12 系统级优先的命中目标）。
//! - recv 循环提供 commit / checkout / branch / history / done / shutdown。
//! - 共享读数据面：commit/checkout/history 经 MM map 命令把**客户端的区块
//!   HPA** 只读映射进自身根的瞬时 VA 0x50600000（与存储区块 VA 不重叠）——
//!   「store 经内核映射后的真实内存访问」逐字节语义；禁止把内容塞进 IPC 流。
//! - **Task G（D40③/D45）interception 检查点**：checkout 在访问点向 PM
//!   cap_query **请求者**是否持有 CAP_STORE_READ——策略在 PM（context），
//!   本服务不内嵌任何策略表，只 query；无权限 → ERR_CAP_DENIED 结构化
//!   拒绝、授权过期 → ERR_CAP_EXPIRED（结构化区分）、通过 → 正常 checkout。
//! - done：回 ack → 打印 final stats → 向 IPC-REG 发 bye。**F1 起不释放区块、
//!   不退出**——3 块 RAM 后端保留继续服务装配器（F1 的图/包 commit 与
//!   checkout），区块回收与退出改由 F1 末 pm 退出协议执行（D43）。
//! - shutdown（F1 终局）：本进程走 pm 退出协议（exit_request → pm 流程：
//!   注销 stor 条目 → 依赖者撤出 → MM 回收 3 块 → 批准 → 内核 exit）。
//!   **批准等待期间继续服务 checkout/commit**（D43「teardown 期间依赖
//!   可读」+ G 场景在 pm 退出协议内自驱的需要，见 wait_exit_approval）。
//!
//! 堆：store / vfs 各自声明 `#[global_allocator]`（独立 .bss）。
//! MEM-2/3/9/10：1MiB+128KiB arena 上 `mem::Heap` 回收（MEM-10 = M8-6 第 35 槽再 +1 页）。
//! 内容寻址对象存于 MM 区块不进堆。

#![no_std]
#![no_main]

extern crate alloc;

use core::arch::global_asm;
use core::cell::{Cell, UnsafeCell};
use core::panic::PanicInfo;

global_asm!(include_str!("../../entry.S"));

use lore_store::backend::{BackendError, BackendStats, DiskBackend, SectorIo, StoreBackend};
use lore_store::{Error as LoreError, Hash, Repo};
use shared::{Error, Message};
use sos_services::blk_protocol::{
    BLK_PID, BLOCK_SIZE as BLK_SEC, CMD_READ as BLK_CMD_READ, CMD_SIZE as BLK_CMD_SIZE,
    CMD_WRITE as BLK_CMD_WRITE, DISK_ID_OFF_RW, DISK_ID_OFF_SIZE, DISK_LORE, ERR_SUCCESS as BLK_OK,
};
use sos_services::bump::BumpAllocator;
use sos_services::cap_protocol::{CAP_STORE_READ, CMD_CAP_QUERY};
use sos_services::clean;
use sos_services::console::{putdec, puthex, puthex_bytes, putstr};
use sos_services::mm_protocol::{CMD_ALLOC, CMD_MAP, PERM_R, PERM_RW};
use sos_services::pm_protocol::PM_PID;
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::quiet;
use sos_services::reg_protocol::CMD_REGISTER;
use sos_services::store_protocol::{
    BRANCH_CREATE, BRANCH_SWITCH, CMD_BRANCH, CMD_BRANCH_TIP, CMD_CHECKOUT, CMD_COMMIT, CMD_DONE,
    CMD_GO, CMD_HISTORY, CMD_SHUTDOWN, ERR_BACKEND, ERR_BRANCH_EXISTS, ERR_BRANCH_NOT_FOUND,
    ERR_BRANCH_TIP_EMPTY, ERR_CAP_DENIED, ERR_CAP_EXPIRED, ERR_HASH_MISMATCH, ERR_INVALID_ARG,
    ERR_MALFORMED_OBJECT, ERR_OBJECT_NOT_FOUND, ERR_REVISION_NOT_FOUND, ERR_SUCCESS, MAGIC_BYE_E2B,
    MAGIC_GO, MAGIC_STORE_READY, NAME_STOR, SCRATCH_VA, STORE_BLOCK_VAS, ST_PID,
};
use sos_services::syscall;

#[global_allocator]
static ALLOC: BumpAllocator = BumpAllocator::new();

/// IPC-REG 的 well-known pid（bye 信号接收方）。
const IP_PID: usize = 3;

/// 单块容量（2MiB）。
const BLOCK_SIZE: usize = 0x20_0000;
/// 对象头：[u32 len LE][32B address]。
const OBJECT_HEADER: usize = 4 + 32;
/// 客户端区块内的内容上限（区块 2MiB 减去 revision/历史等偏移余量）。
const CONTENT_MAX: usize = BLOCK_SIZE - 0x1000;

/// 存储区块（块内顺序对象布局：|len u32|addr 32B|data| 依次追加）。
#[derive(Clone, Copy)]
struct BlockArea {
    base: usize,
    used: usize,
}

/// 3 × 2MiB RAM 对象后端（`StoreBackend` 真实语义：线性扫描寻址、
/// put 去重返回、stats 计数由后端自身维护）。
struct RamBackend {
    areas: [BlockArea; 3],
    objects: u64,
    bytes: u64,
    puts: u64,
    put_deduplicated: u64,
    gets: Cell<u64>,
}

impl RamBackend {
    fn new() -> Self {
        RamBackend {
            areas: [
                BlockArea {
                    base: STORE_BLOCK_VAS[0],
                    used: 0,
                },
                BlockArea {
                    base: STORE_BLOCK_VAS[1],
                    used: 0,
                },
                BlockArea {
                    base: STORE_BLOCK_VAS[2],
                    used: 0,
                },
            ],
            objects: 0,
            bytes: 0,
            puts: 0,
            put_deduplicated: 0,
            gets: Cell::new(0),
        }
    }

    /// 线性扫描：地址命中 → (数据指针, 长度)；否则 None。
    fn find(&self, address: &Hash) -> Option<(usize, usize)> {
        for area in &self.areas {
            let mut pos = area.base;
            let end = area.base + area.used;
            while pos < end {
                // SAFETY：区块由 MM 映射、本进程独占写入；布局由 put 唯一维护。
                let len = u32::from_le_bytes(unsafe {
                    [
                        *(pos as *const u8),
                        *((pos + 1) as *const u8),
                        *((pos + 2) as *const u8),
                        *((pos + 3) as *const u8),
                    ]
                }) as usize;
                let addr_raw = unsafe { core::slice::from_raw_parts((pos + 4) as *const u8, 32) };
                let data = pos + OBJECT_HEADER;
                if address.as_bytes() == addr_raw {
                    return Some((data, len));
                }
                pos = data + len;
            }
        }
        None
    }
}

impl StoreBackend for RamBackend {
    fn get(&self, address: &Hash) -> Result<Option<alloc::vec::Vec<u8>>, BackendError> {
        self.gets.set(self.gets.get() + 1);
        match self.find(address) {
            Some((data, len)) => {
                let mut out = alloc::vec::Vec::with_capacity(len);
                // SAFETY：data 指向本进程已映射区块、len 由对象头给出且布局自洽。
                unsafe {
                    out.extend_from_slice(core::slice::from_raw_parts(data as *const u8, len))
                };
                Ok(Some(out))
            }
            None => Ok(None),
        }
    }

    fn put(&mut self, address: &Hash, data: &[u8]) -> Result<bool, BackendError> {
        self.puts += 1;
        if self.find(address).is_some() {
            // 去重：同地址只存一份（真实单实例存储）。
            self.put_deduplicated += 1;
            return Ok(false);
        }
        let needed = OBJECT_HEADER + data.len();
        let area = self
            .areas
            .iter_mut()
            .find(|a| a.base + a.used + needed <= a.base + BLOCK_SIZE)
            .ok_or(BackendError::new("RAM backend full (3 x 2MiB exhausted)"))?;
        let pos = area.base + area.used;
        // SAFETY：pos 落在本进程已映射区块内（used 游标唯一维护）。
        unsafe {
            let len_bytes = (data.len() as u32).to_le_bytes();
            core::ptr::copy_nonoverlapping(len_bytes.as_ptr(), pos as *mut u8, 4);
            core::ptr::copy_nonoverlapping(address.as_bytes().as_ptr(), (pos + 4) as *mut u8, 32);
            core::ptr::copy_nonoverlapping(
                data.as_ptr(),
                (pos + OBJECT_HEADER) as *mut u8,
                data.len(),
            );
        }
        area.used += needed;
        self.objects += 1;
        self.bytes += data.len() as u64;
        Ok(true)
    }

    fn stats(&self) -> BackendStats {
        BackendStats {
            objects: self.objects,
            bytes: self.bytes,
            puts: self.puts,
            put_deduplicated: self.put_deduplicated,
            gets: self.gets.get(),
        }
    }
}

/// blk disk_id=2 扇区回调。bounce = store 第一块 MM（已映射）。
struct BlkSectors {
    bounce_hpa: usize,
    bounce_va: usize,
    sectors: u64,
}

impl BlkSectors {
    fn probe() -> Option<Self> {
        let hpa = unsafe { (*BLOCK_HPAS.0.get())[0] };
        if hpa == 0 {
            return None;
        }
        let mut req = Message::new();
        req.payload[0] = BLK_CMD_SIZE;
        req.payload[DISK_ID_OFF_SIZE..DISK_ID_OFF_SIZE + 4]
            .copy_from_slice(&DISK_LORE.to_le_bytes());
        if syscall::ipc_send(BLK_PID, &req) != Error::Success {
            return None;
        }
        let reply = wait_blk_reply(BLK_CMD_SIZE)?;
        let err = u32::from_le_bytes([
            reply.payload[4],
            reply.payload[5],
            reply.payload[6],
            reply.payload[7],
        ]);
        if err != BLK_OK {
            return None;
        }
        let sectors = u64::from_le_bytes([
            reply.payload[8],
            reply.payload[9],
            reply.payload[10],
            reply.payload[11],
            reply.payload[12],
            reply.payload[13],
            reply.payload[14],
            reply.payload[15],
        ]);
        if sectors == 0 {
            return None;
        }
        Some(BlkSectors {
            bounce_hpa: hpa,
            bounce_va: STORE_BLOCK_VAS[0],
            sectors,
        })
    }

    fn xfer(&self, lba: u64, write: bool, buf: &mut [u8; 512]) -> Result<(), BackendError> {
        if write {
            // SAFETY：bounce 是本进程已映射的 MM 块起始 512B。
            unsafe {
                core::ptr::copy_nonoverlapping(buf.as_ptr(), self.bounce_va as *mut u8, 512);
            }
        }
        let mut req = Message::new();
        req.payload[0] = if write { BLK_CMD_WRITE } else { BLK_CMD_READ };
        req.payload[4..12].copy_from_slice(&lba.to_le_bytes());
        req.payload[12..20].copy_from_slice(&(self.bounce_hpa as u64).to_le_bytes());
        req.payload[20..24].copy_from_slice(&0u32.to_le_bytes());
        req.payload[DISK_ID_OFF_RW..DISK_ID_OFF_RW + 4].copy_from_slice(&DISK_LORE.to_le_bytes());
        if syscall::ipc_send(BLK_PID, &req) != Error::Success {
            return Err(BackendError::new("blk ipc send failed"));
        }
        let reply = wait_blk_reply(req.payload[0]).ok_or(BackendError::new("blk ipc no reply"))?;
        let err = u32::from_le_bytes([
            reply.payload[4],
            reply.payload[5],
            reply.payload[6],
            reply.payload[7],
        ]);
        if err != BLK_OK {
            return Err(BackendError::new("blk I/O error"));
        }
        if !write {
            unsafe {
                core::ptr::copy_nonoverlapping(self.bounce_va as *const u8, buf.as_mut_ptr(), 512);
            }
        }
        let _ = BLK_SEC;
        Ok(())
    }
}

impl SectorIo for BlkSectors {
    fn read(&self, lba: u64, buf: &mut [u8; 512]) -> Result<(), BackendError> {
        self.xfer(lba, false, buf)
    }
    fn write(&self, lba: u64, buf: &[u8; 512]) -> Result<(), BackendError> {
        let mut tmp = [0u8; 512];
        tmp.copy_from_slice(buf);
        self.xfer(lba, true, &mut tmp)
    }
    fn sectors(&self) -> u64 {
        self.sectors
    }
}

fn wait_blk_reply(cmd: u8) -> Option<Message> {
    loop {
        let reply = recv_reply();
        if reply.sender as usize == BLK_PID && reply.payload[0] == cmd {
            return Some(reply);
        }
        if !quiet() {
            putstr("[sos-services] service-store: unexpected message during blk wait (payload[0]=");
            putdec(reply.payload[0] as usize);
            putstr(") — ignored\n");
        }
    }
}

enum Inner {
    Ram(RamBackend),
    Disk(DiskBackend<BlkSectors>),
}

/// E2b 时 blk 还没起来 → RAM；NORMAL 首次 put 时 blk 已在 → raw。
/// VERIFY 已有对象则不切换，避免丢掉 E2b 证据。
struct SwitchingBackend {
    inner: Inner,
}

impl SwitchingBackend {
    fn new() -> Self {
        SwitchingBackend {
            inner: Inner::Ram(RamBackend::new()),
        }
    }

    fn promote(&mut self) {
        if matches!(self.inner, Inner::Disk(_)) {
            return;
        }
        let empty = match &self.inner {
            Inner::Ram(r) => r.stats().objects == 0,
            Inner::Disk(_) => return,
        };
        if !empty {
            return;
        }
        let Some(secs) = BlkSectors::probe() else {
            return;
        };
        match DiskBackend::mount(secs) {
            Ok(disk) => {
                if !quiet() {
                    putstr("[sos-services] service-store: disk backend ready disk_id=2 part ");
                    putdec(disk.part() as usize);
                    putstr("\n");
                }
                self.inner = Inner::Disk(disk);
            }
            Err(_) => {
                if !quiet() {
                    putstr("[sos-services] service-store: disk backend mount failed — stay RAM\n");
                }
            }
        }
    }
}

impl StoreBackend for SwitchingBackend {
    fn get(&self, address: &Hash) -> Result<Option<alloc::vec::Vec<u8>>, BackendError> {
        match &self.inner {
            Inner::Ram(r) => r.get(address),
            Inner::Disk(d) => d.get(address),
        }
    }
    fn put(&mut self, address: &Hash, data: &[u8]) -> Result<bool, BackendError> {
        self.promote();
        match &mut self.inner {
            Inner::Ram(r) => r.put(address, data),
            Inner::Disk(d) => d.put(address, data),
        }
    }
    fn stats(&self) -> BackendStats {
        match &self.inner {
            Inner::Ram(r) => r.stats(),
            Inner::Disk(d) => d.stats(),
        }
    }
}

/// recv 缓冲。
struct RecvBuf(UnsafeCell<Message>);
/// SAFETY：单 hart 顺序执行（VU 进程无多核、无并发路径）。
unsafe impl Sync for RecvBuf {}
static RECV: RecvBuf = RecvBuf(UnsafeCell::new(Message::new()));

/// 回复缓冲。
struct ReplyBuf(UnsafeCell<Message>);
/// SAFETY：同 RecvBuf。
unsafe impl Sync for ReplyBuf {}
static REPLY: ReplyBuf = ReplyBuf(UnsafeCell::new(Message::new()));

/// 存储区块 HPA（boot 时向 MM 申请并记录；F1 起区块回收由 pm → MM 的
/// reclaim 按 owner 追踪执行，本表仅作 boot 校验记录）。
struct BlockHpas(UnsafeCell<[usize; 3]>);
/// SAFETY：同 RecvBuf。
unsafe impl Sync for BlockHpas {}
static BLOCK_HPAS: BlockHpas = BlockHpas(UnsafeCell::new([0; 3]));

/// 服务入口（entry.S 清 bss 后调用；不返回）。
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    putstr("[sos-services] service-store: boot at VA 0x40000000 (pid 6, well-known store; own Sv39 root; 3 x 2MiB RAM backend via MM)\n");
    // 等 go（IPC-REG 在 D2 done 后发送）：boot 延后使 P1 的 D2 alloc 先占
    // 区块 0（p1.S 硬编码 HPA 0x85600000 校验），D2 证据不回归（D36）。
    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        let err = syscall::ipc_recv(msg);
        if err == Error::Success
            && msg.payload[0] == CMD_GO
            && u32::from_le_bytes([
                msg.payload[4],
                msg.payload[5],
                msg.payload[6],
                msg.payload[7],
            ]) == MAGIC_GO
        {
            break;
        }
    }
    if !quiet() {
        putstr("[sos-services] service-store: go received, booting 3 x 2MiB RAM backend\n");
    }
    boot_blocks();
    let backend = SwitchingBackend::new();
    let mut repo: Repo<SwitchingBackend> = Repo::new(backend);
    if !quiet() {
        putstr("[sos-services] service-store: RAM backend ready — 3 blocks @ VA 0x50000000/0x50200000/0x50400000, recv loop\n");
    }
    // 就绪握手：boot 完成后通知 IPC-REG（其收到后才放行 client-store 的 go，
    // 避免 client 的 commit 与本进程 boot 期间的 MM alloc 回复竞态）。
    let mut ready = Message::new();
    ready.payload[0..4].copy_from_slice(&MAGIC_STORE_READY.to_le_bytes());
    let err = syscall::ipc_send(IP_PID, &ready);
    if !quiet() {
        putstr("[sos-services] service-store: ready signal sent to IPC-REG (err ");
        putdec(err as usize);
        putstr(")\n");
    }
    // F1（D42）：注册自身为进程 provider「stor」——统一键空间的系统级
    // provider（E12 命中目标；本进程死亡时条目经 pm 退出流程自动注销）。
    // 顺序注意：注册必须在 ready 信号**之后**——IPC-REG 的 ready 等待循环
    // 只认 ready 魔数（非 ready 消息会被消费丢弃，注册请求若先到会死锁）。
    register_as_provider();
    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        let err = syscall::ipc_recv(msg);
        if err != Error::Success {
            putstr("[sos-services] service-store: recv error ");
            putdec(err as usize);
            putstr(" — continue\n");
            continue;
        }
        match msg.payload[0] {
            CMD_COMMIT => handle_commit(&mut repo, msg),
            CMD_CHECKOUT => handle_checkout(&repo, msg),
            CMD_BRANCH => handle_branch(&mut repo, msg),
            CMD_HISTORY => handle_history(&repo, msg),
            CMD_DONE => handle_done(&mut repo, msg),
            CMD_BRANCH_TIP => handle_branch_tip(&repo, msg),
            CMD_SHUTDOWN => {
                if !quiet() {
                    putstr("[sos-services] service-store: shutdown received — pm exit protocol (D43: dereg stor -> dependents withdraw -> MM reclaim 3 blocks -> exit)\n");
                }
                let mut req = Message::new();
                req.payload[0] = CMD_EXIT_REQUEST;
                let send_err = syscall::ipc_send(PM_PID, &req);
                if !quiet() {
                    putstr("[sos-services] service-store: exit_request sent to service-pm (pid 1), err ");
                    putdec(send_err as usize);
                    putstr("\n");
                }
                wait_exit_approval(&mut repo);
            }
            other => {
                putstr("[sos-services] service-store: unknown command ");
                putdec(other as usize);
                putstr(" — ignored\n");
            }
        }
    }
}

/// F1（D42）：注册自身为进程 provider「stor」（pid 6，系统级）。
fn register_as_provider() {
    let mut req = Message::new();
    req.payload[0] = CMD_REGISTER;
    req.payload[4..8].copy_from_slice(&NAME_STOR.to_le_bytes());
    req.payload[8..12].copy_from_slice(&(ST_PID as u32).to_le_bytes());
    let err = syscall::ipc_send(IP_PID, &req);
    if err != Error::Success {
        putstr("[sos-services] service-store: provider register send failed err ");
        putdec(err as usize);
        putstr("\n");
        loop {}
    }
    // 等注册回复（loop-until-match：client 已放行，其 commit 可能与回复
    // 交错到达本进程队列——只认 CMD_REGISTER 回显）。
    loop {
        let reply = recv_reply();
        if reply.payload[0] == CMD_REGISTER {
            let reply_err = u32::from_le_bytes([
                reply.payload[4],
                reply.payload[5],
                reply.payload[6],
                reply.payload[7],
            ]);
            if reply_err != 0 {
                putstr("[sos-services] service-store: provider register FAIL err ");
                putdec(reply_err as usize);
                putstr("\n");
                loop {}
            }
            break;
        }
        if !quiet() {
            putstr("[sos-services] service-store: unexpected message during provider register (payload[0]=");
            putdec(reply.payload[0] as usize);
            putstr(") — ignored\n");
        }
    }
    if !quiet() {
        putstr("[sos-services] service-store: registered process provider 'stor' (pid 6) — unified key space (D42), E12 system-provider target\n");
    }
}

/// 等 pm 批准并退出（批准后内核 exit = pm 流程末步；区块回收已由 pm →
/// MM 完成，本进程不再自行 free）。
///
/// **D43「teardown 期间依赖可读」+ Task G（D45）+ Task J4（D50）**：批准
/// 等待期间继续服务 checkout/commit/branch/branch-tip——G 场景在 pm 的
/// store 退出协议内自驱（F1b 之后），彼时本进程正处于批准等待，interception
/// 检查点（checkout 的 D40③ cap query）与场景内容对象 commit 必须继续服务；
/// J4 的 shell `snapshot`/`rollback` 在 J 相位（批准等待）经 branch 命令
/// 真实操作分支。checkout 为只读、commit 为 G 场景的唯一写路径、branch
/// create/switch 为 shell 能力操作的元数据路径（对象只增，不影响已打印的
/// E2b/F1 证据）。其它命令仍忽略（退出流程不扩大服务面）。
fn wait_exit_approval(repo: &mut Repo<SwitchingBackend>) -> ! {
    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        let err = syscall::ipc_recv(msg);
        if err != Error::Success {
            putstr("[sos-services] service-store: recv error ");
            putdec(err as usize);
            putstr(" — continue\n");
            continue;
        }
        // 批准判别含 sender==pm（防御性加固：编号空间与服务命令正交）。
        if msg.sender as usize == PM_PID && msg.payload[0] == CMD_EXIT_REQUEST {
            if !quiet() {
                putstr("[sos-services] service-store: exit granted by service-pm — kernel exit (pm protocol final step)\n");
            }
            syscall::process_exit();
        }
        // D43 teardown 期间依赖可读（G 场景 checkout/commit + J4 branch/tip
        // + **FS-1（D51）history** 继续服务——vfs 的 lorefs bootstrap/rollback
        // 沿分支历史定位树提交（裁决④「bootstrap/rollback 沿历史跳过非树
        // 提交」），历史查询必须在批准等待期间可用）。
        match msg.payload[0] {
            CMD_CHECKOUT => handle_checkout(&*repo, msg),
            CMD_COMMIT => handle_commit(&mut *repo, msg),
            CMD_BRANCH => handle_branch(&mut *repo, msg),
            CMD_BRANCH_TIP => handle_branch_tip(&*repo, msg),
            CMD_HISTORY => handle_history(&*repo, msg),
            other => {
                if !quiet() {
                    putstr("[sos-services] service-store: command ");
                    putdec(other as usize);
                    putstr(" during exit approval wait — ignored\n");
                }
            }
        }
    }
}

/// boot：3 × MM alloc（va 参数 = 存储区块 VA）→ 记录 HPA。
fn boot_blocks() {
    for (i, va) in STORE_BLOCK_VAS.iter().enumerate() {
        let mut req = Message::new();
        req.payload[0] = CMD_ALLOC;
        req.payload[8..16].copy_from_slice(&(*va as u64).to_le_bytes());
        let err = syscall::ipc_send(2, &req); // MM well-known pid 2
        if err != Error::Success {
            putstr("[sos-services] service-store: boot alloc send failed err ");
            putdec(err as usize);
            putstr("\n");
            loop {}
        }
        let reply = recv_reply();
        let reply_err = u32::from_le_bytes([
            reply.payload[4],
            reply.payload[5],
            reply.payload[6],
            reply.payload[7],
        ]);
        let reply_va = u64::from_le_bytes([
            reply.payload[8],
            reply.payload[9],
            reply.payload[10],
            reply.payload[11],
            reply.payload[12],
            reply.payload[13],
            reply.payload[14],
            reply.payload[15],
        ]) as usize;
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
            putstr("[sos-services] service-store: boot alloc ");
            putdec(i + 1);
            putstr("/3 -> HPA ");
            puthex(hpa);
            putstr(", VA ");
            puthex(reply_va);
            putstr(", err ");
            putdec(reply_err as usize);
            putstr("\n");
        }
        if reply_err != 0 || reply_va != *va || hpa == 0 {
            putstr("[sos-services] service-store: boot alloc mismatch, spin\n");
            loop {}
        }
        // SAFETY：单 hart 顺序执行。
        unsafe { (&mut *BLOCK_HPAS.0.get())[i] = hpa };
    }
}

/// 命令 2：commit(hpa, len)——共享读映射 → E2a Repo 真实提交 → revision 写回。
fn handle_commit(repo: &mut Repo<SwitchingBackend>, msg: &Message) {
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
    let len = u32::from_le_bytes([
        msg.payload[12],
        msg.payload[13],
        msg.payload[14],
        msg.payload[15],
    ]) as usize;
    if len == 0 || len > CONTENT_MAX {
        putstr("[sos-services] service-store: commit = InvalidArg (len)\n");
        reply(CMD_COMMIT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if !mm_map(hpa, SCRATCH_VA, PERM_R) {
        reply(CMD_COMMIT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    // 共享读：经内核映射后的真实内存访问，直接借用切片提交（零堆拷贝）。
    // SAFETY：SCRATCH_VA 已映射客户端区块（R），len ≤ 区块大小。
    let content: &[u8] = unsafe { core::slice::from_raw_parts(SCRATCH_VA as *const u8, len) };
    let stats_before = repo.stats();
    let outcome = match repo.commit(content) {
        Ok(outcome) => outcome,
        Err(e) => {
            let code = lore_err_to_code(&e);
            putstr("[sos-services] service-store: commit failed: ");
            putstr(lore_err_str(&e));
            putstr("\n");
            syscall::unmap_block(own_pid(msg), SCRATCH_VA);
            reply(CMD_COMMIT, code, 0, 0);
            return;
        }
    };
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    // revision 写回客户端区块（R|W 重映射同一 VA）。
    if !mm_map(hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_COMMIT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    // SAFETY：SCRATCH_VA 已映射客户端区块（R|W）。
    unsafe {
        core::ptr::copy_nonoverlapping(
            outcome.commit.address().as_bytes().as_ptr(),
            SCRATCH_VA as *mut u8,
            32,
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    let stats_after = repo.stats();
    if !quiet() {
        putstr("[sos-services] service-store: commit -> objects ");
        putdec(stats_before.objects as usize);
        putstr(" -> ");
        putdec(stats_after.objects as usize);
        putstr(" (chunks ");
        putdec(outcome.chunk_count);
        putstr(", deduplicated ");
        putdec(outcome.chunks_deduplicated);
        putstr(")\n");
    }
    reply(
        CMD_COMMIT,
        ERR_SUCCESS,
        outcome.chunk_count as u64,
        outcome.chunks_deduplicated as u64,
    );
}

/// 命令 3：checkout(hpa)——revision 在区块 offset 0；物化 + 逐对象哈希校验后写回。
///
/// **Task G（D40③）interception 检查点**：本服务在访问点向 PM query
/// **请求者**（checkout 请求的 sender）是否持有 CAP_STORE_READ——策略在
/// PM（context，运行时可调），本服务**不内嵌任何策略表，只 query**。
/// 无权限 → ERR_CAP_DENIED 结构化拒绝；授权过期 → ERR_CAP_EXPIRED
/// （与 CapDenied 结构化区分）；通过 → 正常 checkout。
fn handle_checkout(repo: &Repo<SwitchingBackend>, msg: &Message) {
    // ---- D40③ interception 检查点（Task G，D45）：访问点 query PM ----
    let requester = msg.sender as usize;
    let cap_err = pm_cap_query(requester, CAP_STORE_READ);
    if cap_err != shared::Error::Success as u32 {
        if cap_err == shared::Error::CapExpired as u32 {
            putstr("[sos-services] service-store: checkout CapExpired: pid ");
            putdec(requester);
            putstr(" CAP_STORE_READ grant deadline passed (pm cap_query, D40-3 interception; grant consumed)\n");
            reply(CMD_CHECKOUT, ERR_CAP_EXPIRED, 0, 0);
        } else {
            putstr("[sos-services] service-store: checkout CapDenied: pid ");
            putdec(requester);
            putstr(" lacks CAP_STORE_READ (pm cap_query: no snapshot, no valid grant; D40-3 interception)\n");
            reply(CMD_CHECKOUT, ERR_CAP_DENIED, 0, 0);
        }
        return;
    }
    if !quiet() {
        putstr("[sos-services] service-store: checkout cap check ok: pid ");
        putdec(requester);
        putstr(" CAP_STORE_READ (pm cap_query, D40-3)\n");
    }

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
    if !mm_map(hpa, SCRATCH_VA, PERM_R) {
        reply(CMD_CHECKOUT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    // SAFETY：SCRATCH_VA 已映射客户端区块（R）。
    let mut rev_raw = [0u8; 32];
    unsafe {
        core::ptr::copy_nonoverlapping(SCRATCH_VA as *const u8, rev_raw.as_mut_ptr(), 32);
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    let revision = Hash::from(rev_raw);
    let content = match repo.checkout(&revision) {
        Ok(content) => content,
        Err(e) => {
            let code = lore_err_to_code(&e);
            putstr("[sos-services] service-store: checkout failed: ");
            putstr(lore_err_str(&e));
            putstr("\n");
            reply(CMD_CHECKOUT, code, 0, 0);
            return;
        }
    };
    if content.len() > CONTENT_MAX {
        reply(CMD_CHECKOUT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if !mm_map(hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_CHECKOUT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    // SAFETY：SCRATCH_VA 已映射客户端区块（R|W），长度已验证。
    unsafe {
        core::ptr::copy_nonoverlapping(content.as_ptr(), SCRATCH_VA as *mut u8, content.len());
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    if !quiet() {
        putstr("[sos-services] service-store: checkout -> materialized ");
        putdec(content.len());
        putstr(" bytes\n");
    }
    reply(CMD_CHECKOUT, ERR_SUCCESS, content.len() as u64, 0);
}

/// 命令 4：branch(action, name)——create/switch（分支名 4 字节标签去尾随空格）。
fn handle_branch(repo: &mut Repo<SwitchingBackend>, msg: &Message) {
    let action = u32::from_le_bytes([
        msg.payload[4],
        msg.payload[5],
        msg.payload[6],
        msg.payload[7],
    ]);
    let mut tag = [0u8; 4];
    tag.copy_from_slice(&msg.payload[8..12]);
    let name = branch_name(tag);
    let result = match action {
        BRANCH_CREATE => repo.create_branch(&name),
        BRANCH_SWITCH => repo.switch_branch(&name),
        _ => {
            reply(CMD_BRANCH, ERR_INVALID_ARG, 0, 0);
            return;
        }
    };
    match result {
        Ok(()) => {
            // run.sh NORMAL 判定证据行（FS-1：snapshot/rollback 经 vfs →
            // store 分支操作）——N1 例外保留；三模式 debug 分级
            // （2026-08-17）：'D'/'V' 打印、'N' 纯净静默。
            if !clean() {
                putstr("[sos-services] service-store: branch ");
                putstr(if action == BRANCH_CREATE {
                    "create "
                } else {
                    "switch "
                });
                putstr(&name);
                putstr(" -> ok\n");
            }
            reply(CMD_BRANCH, ERR_SUCCESS, 0, 0);
        }
        Err(e) => {
            putstr("[sos-services] service-store: branch failed: ");
            putstr(lore_err_str(&e));
            putstr("\n");
            reply(CMD_BRANCH, lore_err_to_code(&e), 0, 0);
        }
    }
}

/// 命令 8：branch-tip(branch)——J4（D50）追加：shell `snapshot` 打印新分支
/// tip 用。回复 err + seq u64 + revision 前 8 字节 u64；完整 32B 地址由本
/// 日志行打印（puthex_bytes）。分支不存在 → BranchNotFound；tip 空 →
/// BranchTipEmpty（结构化，不吞没）。
fn handle_branch_tip(repo: &Repo<SwitchingBackend>, msg: &Message) {
    let tag: [u8; 4] = msg.payload[4..8].try_into().unwrap();
    let name = branch_name(tag);
    let chain = match repo.history(&name) {
        Ok(chain) => chain,
        Err(e) => {
            putstr("[sos-services] service-store: branch tip failed: ");
            putstr(lore_err_str(&e));
            putstr("\n");
            reply(CMD_BRANCH_TIP, lore_err_to_code(&e), 0, 0);
            return;
        }
    };
    let tip = match chain.first() {
        Some(c) => c,
        None => {
            putstr("[sos-services] service-store: branch tip(");
            putstr(&name);
            putstr(") = BranchTipEmpty\n");
            reply(CMD_BRANCH_TIP, ERR_BRANCH_TIP_EMPTY, 0, 0);
            return;
        }
    };
    let tip_addr = tip.address();
    let addr = tip_addr.as_bytes();
    let prefix = u64::from_le_bytes([
        addr[0], addr[1], addr[2], addr[3], addr[4], addr[5], addr[6], addr[7],
    ]);
    if !quiet() {
        putstr("[sos-services] service-store: branch tip(");
        putstr(&name);
        putstr(") -> seq ");
        putdec(tip.seq as usize);
        putstr(", addr ");
        puthex_bytes(addr);
        putstr("\n");
    }
    reply(CMD_BRANCH_TIP, ERR_SUCCESS, tip.seq, prefix);
}

/// 命令 5：history(branch)——链条目写入客户端区块 offset 0：
/// `[u32 count][(u64 seq)(32B revision) × count]`（最新在前）。
fn handle_history(repo: &Repo<SwitchingBackend>, msg: &Message) {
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
    let name = branch_name(msg.payload[12..16].try_into().unwrap());
    let chain = match repo.history(&name) {
        Ok(chain) => chain,
        Err(e) => {
            putstr("[sos-services] service-store: history failed: ");
            putstr(lore_err_str(&e));
            putstr("\n");
            reply(CMD_HISTORY, lore_err_to_code(&e), 0, 0);
            return;
        }
    };
    if !mm_map(hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_HISTORY, ERR_INVALID_ARG, 0, 0);
        return;
    }
    // SAFETY：SCRATCH_VA 已映射客户端区块（R|W）；条目数有界（链长 × 40 字节 ≪ 区块）。
    unsafe {
        let mut pos = SCRATCH_VA;
        let count_bytes = (chain.len() as u32).to_le_bytes();
        core::ptr::copy_nonoverlapping(count_bytes.as_ptr(), pos as *mut u8, 4);
        pos += 4;
        for commit in &chain {
            let seq_bytes = commit.seq.to_le_bytes();
            core::ptr::copy_nonoverlapping(seq_bytes.as_ptr(), pos as *mut u8, 8);
            pos += 8;
            core::ptr::copy_nonoverlapping(
                commit.address().as_bytes().as_ptr(),
                pos as *mut u8,
                32,
            );
            pos += 32;
        }
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    if !quiet() {
        putstr("[sos-services] service-store: history(");
        putstr(&name);
        putstr(") -> ");
        putdec(chain.len());
        putstr(" entries\n");
    }
    reply(CMD_HISTORY, ERR_SUCCESS, chain.len() as u64, 0);
}

/// 命令 6：done——回 ack → 打印 final stats（E2b 证据行）→ bye → **F1 起
/// 保留 3 块存活**（装配器还需要本服务 commit/checkout 图与包对象；区块
/// 回收与退出改由 F1 末 pm 退出协议执行，D43）。
fn handle_done(repo: &mut Repo<SwitchingBackend>, _msg: &Message) {
    reply(CMD_DONE, ERR_SUCCESS, 0, 0);
    let stats = repo.stats();
    putstr("[sos-services] service-store: E2b final stats — objects ");
    putdec(stats.objects as usize);
    putstr(", bytes ");
    putdec(stats.bytes as usize);
    putstr(", puts ");
    putdec(stats.puts as usize);
    putstr(", deduplicated ");
    putdec(stats.put_deduplicated as usize);
    putstr(", gets ");
    putdec(stats.gets as usize);
    putstr("\n");
    let mut bye = Message::new();
    bye.payload[0..4].copy_from_slice(&MAGIC_BYE_E2B.to_le_bytes());
    let err = syscall::ipc_send(IP_PID, &bye);
    putstr("[sos-services] service-store: E2b terminal — bye sent to IPC-REG (err ");
    putdec(err as usize);
    putstr("), F1 phase: backend retained (3 blocks kept, serving assembly commits/checkouts)\n");
}

/// Task G（D40③）：向 PM query 请求者权限——store 只做访问点 query，
/// 不内嵌任何策略表（策略在 PM，context）。返回 shared::Error 值
/// （Success / CapDenied / CapExpired）。发送失败按 CapDenied 保守拒绝。
fn pm_cap_query(requester: usize, cap: u32) -> u32 {
    let mut req = Message::new();
    req.payload[0] = CMD_CAP_QUERY;
    req.payload[4..12].copy_from_slice(&(requester as u64).to_le_bytes());
    req.payload[12..16].copy_from_slice(&cap.to_le_bytes());
    let err = syscall::ipc_send(PM_PID, &req);
    if err != Error::Success {
        putstr("[sos-services] service-store: cap query send failed err ");
        putdec(err as usize);
        putstr(" — deny (conservative)\n");
        return shared::Error::CapDenied as u32;
    }
    loop {
        let reply = recv_reply();
        if reply.sender as usize == PM_PID && reply.payload[0] == CMD_CAP_QUERY {
            return u32::from_le_bytes([
                reply.payload[4],
                reply.payload[5],
                reply.payload[6],
                reply.payload[7],
            ]);
        }
        if !quiet() {
            putstr(
                "[sos-services] service-store: unexpected message during cap query (payload[0]=",
            );
            putdec(reply.payload[0] as usize);
            putstr(") — ignored\n");
        }
    }
}

/// 经 MM map 命令把客户端区块 HPA 映射进自身根的指定 VA。
/// 返回是否成功（失败已记日志）。
fn mm_map(hpa: usize, va: usize, perm: usize) -> bool {
    let mut req = Message::new();
    req.payload[0] = CMD_MAP;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    req.payload[12..20].copy_from_slice(&(va as u64).to_le_bytes());
    req.payload[20..28].copy_from_slice(&(perm as u64).to_le_bytes());
    let err = syscall::ipc_send(2, &req);
    if err != Error::Success {
        putstr("[sos-services] service-store: mm_map send failed err ");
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
    if !quiet() {
        putstr("[sos-services] service-store: mm_map HPA ");
        puthex(hpa);
        putstr(" -> VA ");
        puthex(va);
        putstr(" (perm ");
        puthex(perm);
        putstr("), err ");
        putdec(reply_err as usize);
        putstr("\n");
    }
    reply_err == 0
}

/// 本进程 pid（内核在 recv 时填写 recver）。
fn own_pid(msg: &Message) -> usize {
    msg.recver as usize
}

/// 等待并校验回复（payload[0] 应回显命令；由调用方按需再校验）。
fn recv_reply() -> Message {
    let reply = unsafe { &mut *REPLY.0.get() };
    let err = syscall::ipc_recv(reply);
    if err != Error::Success {
        putstr("[sos-services] service-store: reply recv failed err ");
        putdec(err as usize);
        putstr("\n");
        loop {}
    }
    *reply
}

/// 回复：payload[0]=命令回显、[4..8]=错误码、[8..16]=值 0、[16..24]=值 1。
fn reply(cmd: u8, code: u32, value0: u64, value1: u64) {
    let sender = unsafe { (&*RECV.0.get()).sender as usize };
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = cmd;
    reply.payload[4..8].copy_from_slice(&code.to_le_bytes());
    reply.payload[8..16].copy_from_slice(&value0.to_le_bytes());
    reply.payload[16..24].copy_from_slice(&value1.to_le_bytes());
    let err = syscall::ipc_send(sender, reply);
    if err != Error::Success {
        putstr("[sos-services] service-store: reply send failed err ");
        putdec(err as usize);
        putstr("\n");
    }
}

/// lore_store::Error → 服务级错误码（store_protocol 错误码命名空间）。
fn lore_err_to_code(e: &LoreError) -> u32 {
    match e {
        LoreError::RevisionNotFound { .. } => ERR_REVISION_NOT_FOUND,
        LoreError::BranchNotFound { .. } => ERR_BRANCH_NOT_FOUND,
        LoreError::BranchExists { .. } => ERR_BRANCH_EXISTS,
        LoreError::BranchTipEmpty { .. } => ERR_BRANCH_TIP_EMPTY,
        LoreError::ObjectNotFound { .. } => ERR_OBJECT_NOT_FOUND,
        LoreError::HashMismatch { .. } => ERR_HASH_MISMATCH,
        LoreError::MalformedObject { .. } => ERR_MALFORMED_OBJECT,
        LoreError::Backend(_) => ERR_BACKEND,
    }
}

/// 错误诊断文案（日志用）。
fn lore_err_str(e: &LoreError) -> &'static str {
    match e {
        LoreError::RevisionNotFound { .. } => "RevisionNotFound",
        LoreError::BranchNotFound { .. } => "BranchNotFound",
        LoreError::BranchExists { .. } => "BranchExists",
        LoreError::BranchTipEmpty { .. } => "BranchTipEmpty",
        LoreError::ObjectNotFound { .. } => "ObjectNotFound",
        LoreError::HashMismatch { .. } => "HashMismatch",
        LoreError::MalformedObject { .. } => "MalformedObject",
        LoreError::Backend(_) => "Backend",
    }
}

/// 4 字节标签 → 分支名（去尾随空格/零字节；如 "main"/"exp "）。
fn branch_name(tag: [u8; 4]) -> alloc::string::String {
    let end = tag
        .iter()
        .rposition(|b| *b != b' ' && *b != 0)
        .map(|i| i + 1)
        .unwrap_or(0);
    alloc::string::String::from_utf8_lossy(&tag[..end]).into_owned()
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[sos-services] service-store PANIC: ");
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
