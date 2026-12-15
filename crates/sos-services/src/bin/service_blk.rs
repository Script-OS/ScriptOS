//! service-blk —— RAM disk 块设备服务（Task J4，well-known pid 11，D50）。
//!
//! VU 用户态进程：独立 Sv39 根（E5）；**映像位于共享包 cache 区**
//! （HPA 0x89A00000 = 0x89000000 + 0xA00000，QEMU loader 装配期装入，
//! run.sh），pm 经 process_create(源=cache 区 HPA) 运行期创建——与
//! service-exec/service-shell 同模式（D46/D49）。
//!
//! 进程形态约束（cache 区 G 阶段只读、VS 段 R|X）：
//! - 映像区（VA 0x40000000..0x40200000）**零写入**——本进程零可变 static
//!   （.bss/.data 为空；blk_entry.S 不清 bss、栈不进映像）；
//! - 可写状态 = MM 区块（VA 0x40400000..0x40600000，pm 经 map_block 映射；
//!   J4 裁决：用 J 相位释放的 G botX 块——0x86000000）：栈
//!   0x40400000..0x40404000（16KiB，向下生长）、recv 缓冲 0x40404100、
//!   send/回复缓冲 0x40404128（各 40B）。
//!
//! 行为（D50——**块设备不是 FS**：只做块号寻址读写，不含任何目录/文件/
//! inode 语义，FS 待用户设计）：
//! - RAM disk 数据面 = 内核共享中间表的 U=1 RW 映射（VA 0x8A000000..0x8C000000）
//!   ——本服务 VU 直读直写（D50）；G 阶段 A guest 本区 RW（hivebase）。
//! - read(块号, 目标共享块 HPA, 块内 offset)：经 MM map 把客户端区块映射进
//!   自身根（SCRATCH_VA，MM map 同款数据面）→ RAM disk VA → 共享块 512B
//!   逐字节搬运 → unmap → 回复。
//! - write(块号, 源共享块 HPA, 块内 offset)：反向搬运（共享块 → RAM disk）。
//! - size：回复块总数与块字节数（盘 0：65536 × 512；盘 1：virtio capacity）。
//! - 越界块号（盘 0 ≥65536 / 盘 1 ≥capacity）/ 非法参数 → 结构化错误
//!   （ERR_OUT_OF_RANGE / ERR_INVALID_ARG），禁止空结果吞没。
//! - FS-BLK / FS-FAT-W：`disk_id` 零兼容（旧客户端清零 = 盘 0）。盘 1 =
//!   virtio-blk（环在 W 块 `0x40410000`，状态 `0x40404200`）。盘 1
//!   `CMD_WRITE` 走 virtio OUT（bounce copy-in）。GO `[4..12]=W_GPA`；
//!   GPA=0 则跳过 virtio init。
//! - 盘 2 是当前 Workspace 的 Lore 持久卷。store 以固定共享页传递一个扇区；
//!   FAT 和 Lore 各有独立的 virtio 设备和 DMA 队列。
//! - boot 时注册 IPC-REG 进程 provider「blk 」（pid 11，D42 统一键空间——
//!   进程死亡时条目经 pm 退出流程自动注销）。
//! - shutdown（pm → blk）：走 pm 退出协议（exit_request → 批准 → 内核
//!   exit；批准等待期间继续服务 read/write/size——D43 teardown 可读）。

#![no_std]
#![no_main]

use core::panic::PanicInfo;

use shared::{Error, Message};
use sos_services::blk_protocol::{
    BLK_MMIO_VA, BLK_PID, BLK_W_VA, BLOCK_COUNT, BLOCK_SIZE, CMD_READ, CMD_SHUTDOWN, CMD_SIZE,
    CMD_WRITE, DISK_ID_OFF_RW, DISK_ID_OFF_SIZE, DISK_RAM, DISK_STORE, DISK_VIRTIO,
    ERR_CAP_DENIED, ERR_INVALID_ARG, ERR_OUT_OF_RANGE, ERR_SUCCESS, GO_MAGIC, NAME_BLK,
    RAMDISK_VBASE, SCRATCH_VA, STORE_SECTOR_OFF,
};
use sos_services::console::{
    audit_dec, audit_str, klog as putstr, klog_dec as putdec, klog_hex as puthex,
};
use sos_services::mm_protocol::{CMD_MAP, PERM_RW};
use sos_services::pm_protocol::{CMD_INJECT_FAULT, PM_PID};
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::quiet;
use sos_services::reg_protocol::CMD_REGISTER;
use sos_services::store_protocol::ST_PID;
use sos_services::syscall;
use sos_services::vfs_protocol::VFS_PID;
use virtio_blk::{BlkError, VirtioBlk, BLK_VIRTIO_OFF, DEVICE_ID_BLK};

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
#[export_name = "_start"]
pub extern "C" fn __service_entry() -> ! {
    rust_main()
}

/// IPC-REG 的 well-known pid（注册目标）。
const IP_PID: usize = 3;
/// MM 的 well-known pid（共享映射请求目标）。
const MM_PID: usize = 2;

/// recv 缓冲（固定 VA，可写状态块内）。
const RECV_MSG: usize = 0x4040_4100;
/// 回复/中转 recv 缓冲（固定 VA，可写状态块内；本进程零可变 static——
/// cache 区映像 R|X 无写，.bss/.data 必须为空，见 blk_entry.S 注释）。
const REPLY_MSG: usize = 0x4040_4128;
/// 当前 Workspace ID 与 FDT VirtIO-blk 拓扑/中断缓存槽（W 块内，`REPLY_MSG` 之后、`VIRTIO_STATE` 之前）。
const WS_ID_SLOT: usize = 0x4040_4180;
const HAS_VIRTIO_SLOT: usize = 0x4040_4184;
const FAT_IRQ_SLOT: usize = 0x4040_4188;
const CAS_IRQ_SLOT: usize = 0x4040_418C;
/// virtio-blk 驱动状态（W 块切片，crate 不持 static）。
const VIRTIO_STATE: usize = 0x4040_4200;

/// 动态交互工作区（无 VirtIO-blk 分配）将私有 32 MiB RAMDISK 切分为：
/// - 扇区 `0..16384`（8 MiB）：`DISK_RAM (0)`；
/// - 扇区 `16384..65536`（24 MiB = 49,152 扇区）：`DISK_STORE (2)` 承载 Lore CAS 卷。
const DYN_RAM_BLOCKS: usize = 16_384;
const DYN_STORE_START_BLOCK: usize = DYN_RAM_BLOCKS;
const DYN_STORE_BLOCKS: usize = BLOCK_COUNT - DYN_RAM_BLOCKS;

#[inline]
fn has_virtio_blk() -> bool {
    unsafe { core::ptr::read_volatile(HAS_VIRTIO_SLOT as *const u32) != 0 }
}

#[inline]
fn disk_irq(disk: u32) -> usize {
    let slot = match disk {
        DISK_VIRTIO => FAT_IRQ_SLOT,
        DISK_STORE => CAS_IRQ_SLOT,
        _ => return 0,
    };
    unsafe { core::ptr::read_volatile(slot as *const u32) as usize }
}

fn virtio_transfer(disk: u32, sector: u64, write: bool) -> Result<(), BlkError> {
    let irq = disk_irq(disk);
    let drv = virtio_drv(disk);
    if irq == 0 {
        return drv.transfer(sector, write);
    }
    let mut waits = 0usize;
    let res = drv.transfer_with_wait(sector, write, |d| {
        if d.ack_interrupt() != 0 {
            let _ = syscall::irq_ack(irq);
            return true;
        }
        if waits >= 4 {
            return false;
        }
        waits += 1;
        let (err, _) = syscall::irq_wait(irq, 500_000);
        let st = d.ack_interrupt();
        if err == Error::Success || st != 0 {
            let _ = syscall::irq_ack(irq);
        }
        true
    });
    if drv.ack_interrupt() != 0 {
        let _ = syscall::irq_ack(irq);
    }
    res
}

/// 优雅下电落盘与设备静默：在 VFS 与 Store 全部退出后，对所有已就绪的 VirtIO-blk 盘发送 `FLUSH` 并复位 DMA 环。
fn virtio_flush_and_quiesce_all() {
    if !has_virtio_blk() {
        return;
    }
    let mut flushed_cnt = 0usize;
    let mut quiesced_cnt = 0usize;
    for disk in [DISK_VIRTIO, DISK_STORE] {
        let irq = disk_irq(disk);
        let drv = virtio_drv(disk);
        if drv.ready_ok {
            let ok = if irq == 0 {
                drv.flush().unwrap_or(false)
            } else {
                let mut waits = 0usize;
                let res = drv.flush_with_wait(|d| {
                    if d.ack_interrupt() != 0 {
                        let _ = syscall::irq_ack(irq);
                        return true;
                    }
                    if waits >= 4 {
                        return false;
                    }
                    waits += 1;
                    let (err, _) = syscall::irq_wait(irq, 500_000);
                    let st = d.ack_interrupt();
                    if err == Error::Success || st != 0 {
                        let _ = syscall::irq_ack(irq);
                    }
                    true
                });
                if drv.ack_interrupt() != 0 {
                    let _ = syscall::irq_ack(irq);
                }
                res.unwrap_or(false)
            };
            if ok {
                flushed_cnt += 1;
            }
        }
        if drv.mmio != 0 {
            drv.quiesce();
            quiesced_cnt += 1;
        }
    }
    if quiesced_cnt > 0 {
        putstr("[service-blk] graceful poweroff: flushed=");
        putdec(flushed_cnt);
        putstr(" quiesced=");
        putdec(quiesced_cnt);
        putstr("\n");
    }
}

#[inline]
fn ram_blocks() -> usize {
    if has_virtio_blk() {
        BLOCK_COUNT
    } else {
        DYN_RAM_BLOCKS
    }
}

/// 服务入口（blk_entry.S 设置栈后调用；不返回）。
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] service-blk: boot at VA 0x40000000\n");
    }

    // 等 pm 的 GO（创建 + 可写块映射后发送；GO 到达即映射已就位）。
    // payload 经 volatile 读取：内核在 ecall 期间写入 recv 缓冲，编译器对
    // 跨 ecall 的普通载荷读存在 layout 敏感的 O2 误调度（Task I 实测同病类，
    // 见 service_pm payload_u32 注释），volatile 强制真实加载。
    let mut msg = Message::new();
    loop {
        let err = syscall::ipc_recv(&mut msg);
        let magic = unsafe { core::ptr::read_volatile(msg.payload.as_ptr() as *const u32) };
        if err == Error::Success && magic == GO_MAGIC {
            break;
        }
    }
    let w_gpa = payload_u64(&msg, 4) as usize;
    let irq_pair = payload_u32(&msg, 12);
    let topo_mode = payload_u32(&msg, 16);
    virtio_boot(w_gpa, irq_pair & 0xFFFF, irq_pair >> 16, topo_mode);
    putstr("[service-blk] ready (ramdisk 32 MiB)\n");

    // D42（统一键空间）：注册自身为进程 provider「blk 」——本进程死亡时
    // 条目经 pm 退出流程自动注销（provided-by 存活绑定）。
    register_as_provider();
    sos_services::schema::publish_schema(NAME_BLK, BLK_PID, sos_services::schema::BLK_OPS);

    loop {
        let msg = recv_msg_mut();
        let err = syscall::ipc_recv(msg);
        if err != Error::Success {
            putstr("[sos-services] service-blk: recv error ");
            putdec(err as usize);
            putstr(" — continue\n");
            continue;
        }
        let cmd = unsafe { core::ptr::read_volatile(msg.payload.as_ptr()) };
        if service_store_io(msg) {
            continue;
        }
        match cmd {
            CMD_INJECT_FAULT if msg.sender as usize == PM_PID => unsafe {
                let _ = core::ptr::read_volatile(shared::USER_STACK_GUARD_VA as *const u8);
            },
            CMD_READ => handle_read(msg),
            CMD_WRITE => handle_write(msg),
            CMD_SIZE => handle_size(msg),
            CMD_SHUTDOWN => {
                let sender =
                    unsafe { core::ptr::read_volatile(&msg.sender as *const u32) } as usize;
                if sender != PM_PID {
                    reply(CMD_SHUTDOWN, ERR_CAP_DENIED, 0, 0);
                    continue;
                }
                if !quiet() {
                    putstr("[sos-services] service-blk: shutdown received from pm — pm exit protocol (D43)\n");
                }
                let mut req = Message::new();
                req.payload[0] = CMD_EXIT_REQUEST;
                let send_err = syscall::ipc_send(PM_PID, &req);
                if !quiet() {
                    putstr(
                        "[sos-services] service-blk: exit_request sent to service-pm (pid 1), err ",
                    );
                    putdec(send_err as usize);
                    putstr("\n");
                }
                wait_exit_approval();
            }
            other => {
                putstr("[sos-services] service-blk: unknown command ");
                putdec(other as usize);
                putstr(" — ignored\n");
            }
        }
    }
}

/// D42：注册自身为进程 provider「blk 」（pid 11，系统级）。
fn register_as_provider() {
    let mut req = Message::new();
    req.payload[0] = CMD_REGISTER;
    req.payload[4..8].copy_from_slice(&NAME_BLK.to_le_bytes());
    req.payload[8..12].copy_from_slice(&(BLK_PID as u32).to_le_bytes());
    let err = syscall::ipc_send(IP_PID, &req);
    if err != Error::Success {
        putstr("[sos-services] service-blk: provider register send failed err ");
        putdec(err as usize);
        putstr("\n");
        loop {}
    }
    // 等注册回复（只认 CMD_REGISTER 回显；载荷 volatile——理由见
    // payload_u32 注释）。
    loop {
        let reply = recv_reply();
        let cmd = unsafe { core::ptr::read_volatile(reply.payload.as_ptr()) };
        if cmd == CMD_REGISTER {
            let reply_err = payload_u32(&reply, 4);
            if reply_err != 0 {
                putstr("[sos-services] service-blk: provider register FAIL err ");
                putdec(reply_err as usize);
                putstr("\n");
                loop {}
            }
            break;
        }
        if !quiet() {
            putstr("[sos-services] service-blk: unexpected message during provider register (payload[0]=");
            putdec(reply.payload[0] as usize);
            putstr(") — ignored\n");
        }
    }
    if !quiet() {
        putstr("[sos-services] service-blk: registered provider 'blk ' (pid 11) — unified key space (D42), D50 block device\n");
    }
}

/// 等 pm 批准并退出；期间继续服务 read/write/size（D43 teardown 可读）。
fn wait_exit_approval() -> ! {
    loop {
        let msg = recv_msg_mut();
        let err = syscall::ipc_recv(msg);
        if err != Error::Success {
            putstr("[sos-services] service-blk: recv error ");
            putdec(err as usize);
            putstr(" — continue\n");
            continue;
        }
        // 批准判别含 sender==pm（防御性加固：编号空间与服务命令正交）。
        let sender = unsafe { core::ptr::read_volatile(&msg.sender as *const u32) };
        let cmd = unsafe { core::ptr::read_volatile(msg.payload.as_ptr()) };
        if sender as usize == PM_PID && cmd == CMD_EXIT_REQUEST {
            virtio_flush_and_quiesce_all();
            if !quiet() {
                putstr("[sos-services] service-blk: exit granted by service-pm — kernel exit (pm protocol final step)\n");
            }
            syscall::process_exit();
        }
        if service_store_io(msg) {
            continue;
        }
        match cmd {
            CMD_READ => handle_read(msg),
            CMD_WRITE => handle_write(msg),
            CMD_SIZE => handle_size(msg),
            CMD_SHUTDOWN => {
                if sender as usize != PM_PID {
                    reply(CMD_SHUTDOWN, ERR_CAP_DENIED, 0, 0);
                }
            }
            other => {
                if !quiet() {
                    putstr("[sos-services] service-blk: command ");
                    putdec(other as usize);
                    putstr(" during exit approval wait — ignored\n");
                }
            }
        }
    }
}

/// 命令 1：read(块号, 目标共享块 HPA, offset)——RAM disk → 共享块 512B。
/// 数据面：MM map 共享块 → 本进程 SCRATCH_VA（R|W，内核 map_block 真实
/// 映射）→ 逐字节搬运 → unmap。越界块号 → ERR_OUT_OF_RANGE 结构化。
/// **载荷解析纪律**：recv 缓冲由内核在 ecall 期间写入，全部载荷经
/// payload_u32/payload_u64 volatile 读取（跨 ecall 纪律，Task I
/// payload_u32 / pm 同病类先例）。注：J4 实测 blktest MISMATCH 根因 =
/// 客户端缓冲 VA 几何不一致（BLK_BUF_VA 块内 1MiB vs 载荷 offset 64KiB，
/// 已修），非本进程载荷解析错误。
fn handle_read(msg: &Message) {
    let disk = payload_u32(msg, DISK_ID_OFF_RW);
    if disk != DISK_RAM {
        handle_disk1_read(msg, disk);
        return;
    }
    let sender = unsafe { core::ptr::read_volatile(&msg.sender as *const u32) } as usize;
    let block_no = payload_u64(msg, 4) as usize;
    let hpa = payload_u64(msg, 12) as usize;
    let offset = payload_u32(msg, 20) as usize;
    let max_blocks = ram_blocks();

    if block_no >= max_blocks {
        putstr("[sos-services] service-blk: read block ");
        putdec(block_no);
        putstr(" = OutOfRange (max ");
        putdec(max_blocks - 1);
        putstr(")\n");
        reply(CMD_READ, ERR_OUT_OF_RANGE, 0, 0);
        return;
    }
    if offset + BLOCK_SIZE > 0x20_0000 {
        putstr("[sos-services] service-blk: read block ");
        putdec(block_no);
        putstr(" = InvalidArg (offset)\n");
        reply(CMD_READ, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if let Err(code) = mm_map(hpa, sender) {
        putstr("[sos-services] service-blk: read block ");
        putdec(block_no);
        putstr(" = map rejected\n");
        reply(CMD_READ, code, 0, 0);
        return;
    }
    // SAFETY：RAM disk VA 由内核共享中间表 U=1 RW 映射（D50）；SCRATCH_VA
    // 由 MM map 映射进本进程根（R|W，2MiB 区块内 offset 已校验）。
    let src = RAMDISK_VBASE + block_no * BLOCK_SIZE;
    copy_bytes(SCRATCH_VA + offset, src);
    syscall::unmap_block(BLK_PID, SCRATCH_VA);
    if !quiet() {
        putstr("[sos-services] service-blk: read block ");
        putdec(block_no);
        putstr(" -> shared block 512B (data plane via MM map)\n");
    }
    reply(CMD_READ, ERR_SUCCESS, BLOCK_SIZE as u64, 0);
}

/// 命令 2：write(块号, 源共享块 HPA, offset)——共享块 → RAM disk 512B。
fn handle_write(msg: &Message) {
    let disk = payload_u32(msg, DISK_ID_OFF_RW);
    if disk == DISK_VIRTIO {
        handle_disk1_write(msg);
        return;
    }
    if disk != DISK_RAM {
        putstr("[sos-services] service-blk: write disk ");
        putdec(disk as usize);
        putstr(" = InvalidArg (unknown disk_id)\n");
        reply(CMD_WRITE, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let sender = unsafe { core::ptr::read_volatile(&msg.sender as *const u32) } as usize;
    let block_no = payload_u64(msg, 4) as usize;
    let hpa = payload_u64(msg, 12) as usize;
    let offset = payload_u32(msg, 20) as usize;
    let max_blocks = ram_blocks();

    if block_no >= max_blocks {
        putstr("[sos-services] service-blk: write block ");
        putdec(block_no);
        putstr(" = OutOfRange (max ");
        putdec(max_blocks - 1);
        putstr(")\n");
        reply(CMD_WRITE, ERR_OUT_OF_RANGE, 0, 0);
        return;
    }
    if offset + BLOCK_SIZE > 0x20_0000 {
        putstr("[sos-services] service-blk: write block ");
        putdec(block_no);
        putstr(" = InvalidArg (offset)\n");
        reply(CMD_WRITE, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if let Err(code) = mm_map(hpa, sender) {
        putstr("[sos-services] service-blk: write block ");
        putdec(block_no);
        putstr(" = map rejected\n");
        reply(CMD_WRITE, code, 0, 0);
        return;
    }
    // SAFETY：同 handle_read（方向相反）。
    let dst = RAMDISK_VBASE + block_no * BLOCK_SIZE;
    copy_bytes(dst, SCRATCH_VA + offset);
    syscall::unmap_block(BLK_PID, SCRATCH_VA);
    if !quiet() {
        putstr("[sos-services] service-blk: write block ");
        putdec(block_no);
        putstr(" <- shared block 512B (data plane via MM map)\n");
    }
    reply(CMD_WRITE, ERR_SUCCESS, BLOCK_SIZE as u64, 0);
}

/// 512B 逐字节搬运（dst ← src；运行时地址参数 + volatile）。
/// **#[inline(never)]**：布局隔离纵深（本循环若内联进 handle_read/write
/// 会与 mm_map/reply 等 ecall 序列合并成大函数，寄存器压力叠加，riscv64
/// 后端，Task I payload_u32 / J 行长同病类先例）；volatile 读写为跨 ecall
/// 纪律。注：J4 实测 blktest MISMATCH 根因 = 客户端缓冲 VA 几何不一致
/// （已修），非本函数搬运错误。
#[inline(never)]
fn copy_bytes(dst: usize, src: usize) {
    for i in 0..BLOCK_SIZE {
        // SAFETY：dst/src 为已映射区内的运行时地址（调用方保证）。
        unsafe {
            core::ptr::write_volatile(
                (dst + i) as *mut u8,
                core::ptr::read_volatile((src + i) as *const u8),
            );
        }
    }
}

/// 命令 3：size——块总数与块字节数。盘 0 文案逐字（J4 grep 锚）。
fn handle_size(msg: &Message) {
    let disk = payload_u32(msg, DISK_ID_OFF_SIZE);
    if disk == DISK_VIRTIO {
        handle_disk1_size();
        return;
    }
    if disk != DISK_RAM {
        putstr("[sos-services] service-blk: size disk ");
        putdec(disk as usize);
        putstr(" = InvalidArg (unknown disk_id)\n");
        reply(CMD_SIZE, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let blocks = ram_blocks();
    if !quiet() {
        putstr("[sos-services] service-blk: size -> ");
        putdec(blocks);
        putstr(" blocks x ");
        putdec(BLOCK_SIZE);
        putstr("B (ramdisk 0x42000000..0x44000000, D50)\n");
    }
    reply(CMD_SIZE, ERR_SUCCESS, blocks as u64, BLOCK_SIZE as u64);
}

/// QEMU exposes FAT and CAS on separate MMIO queues for interactive Workspaces 0 and 1,
/// privately mapped into `service-blk` at `BLK_MMIO_VA + index * 0x1000`.
/// Dynamic interactive Workspaces (`ws >= 2`) skip VirtIO-blk MMIO and back `DISK_STORE`
/// with the upper 24 MiB of their private RAMDISK.
fn virtio_boot(w_hpa: usize, fat_irq: u32, cas_irq: u32, topo_mode: u32) {
    let (err, data) = syscall::workspace(shared::WS_OP_SELF as usize, 0, 0);
    let workspace = data & 0xff;
    assert!(err == Error::Success);
    let has_virtio = match topo_mode {
        1 => true,
        2 => false,
        _ => workspace < shared::virt_mmio::BLOCK.len(),
    };
    unsafe {
        core::ptr::write_volatile(WS_ID_SLOT as *mut u32, workspace as u32);
        core::ptr::write_volatile(HAS_VIRTIO_SLOT as *mut u32, u32::from(has_virtio));
        core::ptr::write_volatile(FAT_IRQ_SLOT as *mut u32, if has_virtio { fat_irq } else { 0 });
        core::ptr::write_volatile(CAS_IRQ_SLOT as *mut u32, if has_virtio { cas_irq } else { 0 });
    }
    if has_virtio {
        for (index, disk) in [DISK_VIRTIO, DISK_STORE].into_iter().enumerate() {
            let mmio = BLK_MMIO_VA + index * 0x1000;
            let offset = BLK_VIRTIO_OFF + index * 0x2000;
            let hpa = if w_hpa == 0 { 0 } else { w_hpa + offset };
            *virtio_drv(disk) = VirtioBlk::new(mmio, BLK_W_VA + offset, hpa);
        }
    } else {
        for disk in [DISK_VIRTIO, DISK_STORE] {
            *virtio_drv(disk) = VirtioBlk::new(0, 0, 0);
        }
    }
}

fn ensure_virtio(drv: &mut VirtioBlk) -> bool {
    if drv.ready_ok {
        return true;
    }
    if drv.dma_hpa == 0 {
        return false;
    }
    match drv.init() {
        Ok(()) => {
            putstr("[service-blk] virtio-blk mmio ");
            puthex(drv.mmio);
            putstr(" DeviceID ");
            putdec(DEVICE_ID_BLK as usize);
            putstr(" DRIVER_OK, capacity ");
            putdec(drv.capacity as usize);
            putstr(" sectors\n");
            true
        }
        Err(_) => {
            putstr("[sos-services] service-blk: virtio-blk init failed stage ");
            putdec(drv.init_stage as usize);
            putstr(" (disk 1 unavailable)\n");
            false
        }
    }
}

fn handle_disk1_read(msg: &Message, disk: u32) {
    if disk != DISK_VIRTIO {
        putstr("[sos-services] service-blk: read disk ");
        putdec(disk as usize);
        putstr(" = InvalidArg (unknown disk_id)\n");
        reply(CMD_READ, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let sender = unsafe { core::ptr::read_volatile(&msg.sender as *const u32) } as usize;
    if sender != VFS_PID {
        reply(CMD_READ, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let drv = virtio_drv(DISK_VIRTIO);
    if !ensure_virtio(drv) {
        putstr("[sos-services] service-blk: read disk 1 = InvalidArg (virtio not ready)\n");
        reply(CMD_READ, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let block_no = payload_u64(msg, 4);
    let hpa = payload_u64(msg, 12) as usize;
    let offset = payload_u32(msg, 20) as usize;
    let cap = drv.capacity_sectors();
    if block_no >= cap {
        putstr("[sos-services] service-blk: read disk 1 block ");
        putdec(block_no as usize);
        putstr(" = OutOfRange (max ");
        putdec(cap.saturating_sub(1) as usize);
        putstr(")\n");
        reply(CMD_READ, ERR_OUT_OF_RANGE, 0, 0);
        return;
    }
    if offset + BLOCK_SIZE > 0x20_0000 {
        putstr("[sos-services] service-blk: read disk 1 = InvalidArg (offset)\n");
        reply(CMD_READ, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let bounce = drv.bounce_va();
    match virtio_transfer(DISK_VIRTIO, block_no, false) {
        Ok(()) => {
            if let Err(code) = mm_map(hpa, sender) {
                putstr("[sos-services] service-blk: read disk 1 = map rejected (copy-out)\n");
                reply(CMD_READ, code, 0, 0);
                return;
            }
            copy_bytes(SCRATCH_VA + offset, bounce);
            syscall::unmap_block(BLK_PID, SCRATCH_VA);
            if !quiet() {
                putstr("[sos-services] service-blk: read disk 1 block ");
                putdec(block_no as usize);
                putstr(" -> client 512B (virtio-blk DMA)\n");
            }
            reply(CMD_READ, ERR_SUCCESS, BLOCK_SIZE as u64, 0);
        }
        Err(BlkError::DeviceError) | Err(BlkError::IoError) => {
            putstr("[sos-services] service-blk: read disk 1 block ");
            putdec(block_no as usize);
            putstr(" = InvalidArg (virtio I/O)\n");
            reply(CMD_READ, ERR_INVALID_ARG, 0, 0);
        }
    }
}

fn handle_disk1_write(msg: &Message) {
    let sender = unsafe { core::ptr::read_volatile(&msg.sender as *const u32) } as usize;
    if sender != VFS_PID {
        reply(CMD_WRITE, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let drv = virtio_drv(DISK_VIRTIO);
    if !ensure_virtio(drv) {
        putstr("[sos-services] service-blk: write disk 1 = InvalidArg (virtio not ready)\n");
        reply(CMD_WRITE, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let block_no = payload_u64(msg, 4);
    let hpa = payload_u64(msg, 12) as usize;
    let offset = payload_u32(msg, 20) as usize;
    let cap = drv.capacity_sectors();
    if block_no >= cap {
        putstr("[sos-services] service-blk: write disk 1 block ");
        putdec(block_no as usize);
        putstr(" = OutOfRange (max ");
        putdec(cap.saturating_sub(1) as usize);
        putstr(")\n");
        reply(CMD_WRITE, ERR_OUT_OF_RANGE, 0, 0);
        return;
    }
    if offset + BLOCK_SIZE > 0x20_0000 {
        putstr("[sos-services] service-blk: write disk 1 = InvalidArg (offset)\n");
        reply(CMD_WRITE, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if let Err(code) = mm_map(hpa, sender) {
        putstr("[sos-services] service-blk: write disk 1 = map rejected (copy-in)\n");
        reply(CMD_WRITE, code, 0, 0);
        return;
    }
    let bounce = drv.bounce_va();
    copy_bytes(bounce, SCRATCH_VA + offset);
    syscall::unmap_block(BLK_PID, SCRATCH_VA);
    match virtio_transfer(DISK_VIRTIO, block_no, true) {
        Ok(()) => {
            if !quiet() {
                putstr("[sos-services] service-blk: write disk 1 block ");
                putdec(block_no as usize);
                putstr(" <- client 512B (virtio-blk DMA)\n");
            }
            reply(CMD_WRITE, ERR_SUCCESS, BLOCK_SIZE as u64, 0);
        }
        Err(BlkError::DeviceError) | Err(BlkError::IoError) => {
            putstr("[sos-services] service-blk: write disk 1 block ");
            putdec(block_no as usize);
            putstr(" = InvalidArg (virtio I/O)\n");
            reply(CMD_WRITE, ERR_INVALID_ARG, 0, 0);
        }
    }
}

fn handle_disk1_size() {
    if !has_virtio_blk() {
        reply(CMD_SIZE, ERR_SUCCESS, 0, BLOCK_SIZE as u64);
        return;
    }
    let drv = virtio_drv(DISK_VIRTIO);
    if !ensure_virtio(drv) {
        putstr("[sos-services] service-blk: size disk 1 = InvalidArg (virtio not ready)\n");
        reply(CMD_SIZE, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let cap = drv.capacity_sectors();
    if !quiet() {
        putstr("[sos-services] service-blk: size disk 1 -> ");
        putdec(cap as usize);
        putstr(" blocks x ");
        putdec(BLOCK_SIZE);
        putstr("B (virtio-blk capacity)\n");
    }
    reply(CMD_SIZE, ERR_SUCCESS, cap, BLOCK_SIZE as u64);
}

#[inline]
fn virtio_drv(disk: u32) -> &'static mut VirtioBlk {
    // SAFETY：固定 VA 的可写区块；本进程唯一使用者（单 hart 顺序执行）。
    unsafe { &mut *(VIRTIO_STATE as *mut VirtioBlk).add((disk - DISK_VIRTIO) as usize) }
}

/// Store and blk exchange sectors through one non-DMA page. This path needs no MM or REG calls.
fn service_store_io(msg: &Message) -> bool {
    if msg.sender as usize != ST_PID {
        return false;
    }
    let cmd = msg.payload[0];
    let disk_offset = match cmd {
        CMD_SIZE => DISK_ID_OFF_SIZE,
        CMD_READ | CMD_WRITE => DISK_ID_OFF_RW,
        _ => return false,
    };
    if payload_u32(msg, disk_offset) != DISK_STORE {
        return false;
    }
    let lba = payload_u64(msg, 4);
    let (err, value) = if !has_virtio_blk() {
        if cmd == CMD_SIZE {
            (ERR_SUCCESS, DYN_STORE_BLOCKS as u64)
        } else if lba >= DYN_STORE_BLOCKS as u64 {
            (ERR_OUT_OF_RANGE, 0)
        } else {
            let page = BLK_W_VA + STORE_SECTOR_OFF;
            let sector_va = RAMDISK_VBASE + (DYN_STORE_START_BLOCK + lba as usize) * BLOCK_SIZE;
            if cmd == CMD_WRITE {
                copy_bytes(sector_va, page);
            } else {
                copy_bytes(page, sector_va);
            }
            (ERR_SUCCESS, BLOCK_SIZE as u64)
        }
    } else {
        let drv = virtio_drv(DISK_STORE);
        if !ensure_virtio(drv) {
            (ERR_INVALID_ARG, 0)
        } else {
            let cap = drv.capacity_sectors();
            if cmd == CMD_SIZE {
                (ERR_SUCCESS, cap)
            } else if lba >= cap {
                (ERR_OUT_OF_RANGE, 0)
            } else {
                let page = BLK_W_VA + STORE_SECTOR_OFF;
                let bounce = drv.bounce_va();
                if cmd == CMD_WRITE {
                    copy_bytes(bounce, page);
                }
                match virtio_transfer(DISK_STORE, lba, cmd == CMD_WRITE) {
                    Ok(()) => {
                        if cmd == CMD_READ {
                            copy_bytes(page, bounce);
                        }
                        (ERR_SUCCESS, BLOCK_SIZE as u64)
                    }
                    Err(_) => (ERR_INVALID_ARG, 0),
                }
            }
        }
    };
    let mut response = Message::new();
    response.payload[0] = cmd;
    response.payload[4..8].copy_from_slice(&err.to_le_bytes());
    response.payload[8..16].copy_from_slice(&value.to_le_bytes());
    syscall::ipc_send(ST_PID, &response);
    true
}

/// 经 MM map 命令按真实 IPC `sender` 归属校验把客户端区块（或 `hpa == 0` 调用方 `BlockLease`）映射进 SCRATCH_VA（R|W）。
fn mm_map(hpa: usize, expected_owner: usize) -> Result<(), u32> {
    let mut req = Message::new();
    req.payload[0] = CMD_MAP;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    req.payload[12..20].copy_from_slice(&(SCRATCH_VA as u64).to_le_bytes());
    req.payload[20..28].copy_from_slice(&(PERM_RW as u64).to_le_bytes());
    req.payload[28..32].copy_from_slice(&(expected_owner as u32).to_le_bytes());
    let err = syscall::ipc_send(MM_PID, &req);
    if err != Error::Success {
        putstr("[sos-services] service-blk: mm_map send failed err ");
        putdec(err as usize);
        putstr("\n");
        return Err(ERR_INVALID_ARG);
    }
    let reply = loop {
        let msg = recv_reply();
        if !service_store_io(&msg) {
            break msg;
        }
    };
    let reply_err = payload_u32(&reply, 4);
    if !quiet() {
        putstr("[sos-services] service-blk: mm_map HPA ");
        puthex(hpa);
        putstr(" -> VA ");
        puthex(SCRATCH_VA);
        putstr(" (perm RW), err ");
        putdec(reply_err as usize);
        putstr("\n");
    }
    if reply_err == 0 {
        Ok(())
    } else if reply_err == Error::CapDenied as u32 || reply_err == Error::CapExpired as u32 {
        Err(ERR_CAP_DENIED)
    } else {
        Err(ERR_INVALID_ARG)
    }
}

/// 等待并校验回复（payload[0] 应回显命令；由调用方按需再校验）。
fn recv_reply() -> Message {
    let reply = reply_msg_mut();
    let err = syscall::ipc_recv(reply);
    if err != Error::Success {
        putstr("[sos-services] service-blk: reply recv failed err ");
        putdec(err as usize);
        putstr("\n");
        loop {}
    }
    *reply
}

/// 回复：payload[0]=命令回显、[4..8]=错误码、[8..16]=值 0、[16..24]=值 1。
fn reply(cmd: u8, code: u32, value0: u64, value1: u64) {
    // sender 由内核在 recv 期间写入——volatile（理由见 payload_u32 注释）。
    let sender =
        unsafe { core::ptr::read_volatile(&(*(RECV_MSG as *const Message)).sender as *const u32) }
            as usize;
    let reply = reply_msg_mut();
    *reply = Message::new();
    reply.payload[0] = cmd;
    reply.payload[4..8].copy_from_slice(&code.to_le_bytes());
    reply.payload[8..16].copy_from_slice(&value0.to_le_bytes());
    reply.payload[16..24].copy_from_slice(&value1.to_le_bytes());
    let err = syscall::ipc_send(sender, reply);
    if err != Error::Success {
        putstr("[sos-services] service-blk: reply send failed err ");
        putdec(err as usize);
        putstr("\n");
    }
}

/// Message.payload 的 4 字节对齐 offset 读 u32（**volatile 强制真实加载**）。
/// 依据（Task I/pm payload_u32 同病类）：recv 缓冲内容由内核在 ecall 期间
/// 写入；编译器对同一缓冲的跨 ecall 普通索引读存在 layout 敏感的 O2
/// 误调度面（riscv64 后端）。volatile 读为跨 ecall 纪律。注：J4 实测
/// blktest MISMATCH 根因 = 客户端缓冲 VA 几何不一致（已修），与本解析
/// 路径无关。
fn payload_u32(msg: &Message, off: usize) -> u32 {
    // SAFETY：off 为 4 对齐（4/12/20）；Message 布局见 shared/ 契约。
    unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(off) as *const u32) }
}

/// Message.payload 的 4 字节对齐 offset 读 u64（两个 volatile u32 组合，
/// 避免 8 字节对齐假设；理由见 [`payload_u32`]）。
fn payload_u64(msg: &Message, off: usize) -> u64 {
    (payload_u32(msg, off) as u64) | ((payload_u32(msg, off + 4) as u64) << 32)
}

#[inline]
fn recv_msg_mut() -> &'static mut Message {
    // SAFETY：固定 VA 的可写区块；本进程唯一使用者（单 hart 顺序执行）。
    unsafe { &mut *(RECV_MSG as *mut Message) }
}

#[inline]
fn reply_msg_mut() -> &'static mut Message {
    // SAFETY：固定 VA 的可写区块；本进程唯一使用者（单 hart 顺序执行）。
    unsafe { &mut *(REPLY_MSG as *mut Message) }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    audit_str("[service-blk] PANIC: ");
    if let Some(location) = info.location() {
        audit_str(location.file());
        audit_str(":");
        audit_dec(location.line() as usize);
    } else {
        audit_str("unknown location");
    }
    audit_str("\n");
    loop {}
}
