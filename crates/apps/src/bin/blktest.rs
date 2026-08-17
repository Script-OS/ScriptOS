//! apps/bin/blktest —— Task M2（D52）：`blktest` = /bin/blktest。
//!
//! blk 客户端（J4 同款几何，判定等价迁移——旧 shell 内建行 → app 行）：
//! W 块内 512B 缓冲（offset 0x10000）确定性模式 → blk CMD_WRITE（块 42，
//! 共享块数据面）→ 缓冲破坏 → CMD_READ → 逐字节校验 → 越界块号 65536
//! 结构化 OutOfRange → CMD_SIZE 几何行。数据面 = 内核 map_block 共享
//! 映射经 blk 搬运，禁止 IPC 消息流冒充。退出走 apps::cmd
//! exit_protocol（协议退出零死亡记录）。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("../../entry.S"));

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::cmd::exit_protocol;
#[cfg(target_arch = "riscv64")]
use shared::{Error, Message};
#[cfg(target_arch = "riscv64")]
use sos_services::blk_protocol::{
    BLK_PID, BLOCK_COUNT, BLOCK_SIZE, CMD_READ, CMD_SIZE, CMD_WRITE, ERR_OUT_OF_RANGE, ERR_SUCCESS,
};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, puthex, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::syscall;

/// blktest 块号（42——POC 任意块号；往返校验的真实块号寻址证据，J4 同款）。
#[cfg(target_arch = "riscv64")]
const BLK_TEST_BLOCK: u64 = 42;
/// blk 缓冲块内 offset（0x10000；缓冲 VA = BLK_BUF_VA，几何一致 J4 纪律）。
#[cfg(target_arch = "riscv64")]
const BLK_BUF_OFF: u32 = 0x10000;

/// 写 512B 确定性模式（byte i = (i*37+11) & 0xFF；#[inline(never)] +
/// volatile——布局隔离与跨 ecall 纪律，J4 shell 同款）。
#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn write_pattern() {
    for i in 0..BLOCK_SIZE {
        let b = ((i as u32).wrapping_mul(37).wrapping_add(11) & 0xFF) as u8;
        // SAFETY：BLK_BUF_VA 在 W 块内（GO 后已映射）。
        unsafe { core::ptr::write_volatile((client::BLK_BUF_VA + i) as *mut u8, b) };
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn corrupt_buffer() {
    for i in 0..BLOCK_SIZE {
        // SAFETY：同 write_pattern。
        unsafe { core::ptr::write_volatile((client::BLK_BUF_VA + i) as *mut u8, 0xAA) };
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn verify_pattern() -> bool {
    for i in 0..BLOCK_SIZE {
        let expect = ((i as u32).wrapping_mul(37).wrapping_add(11) & 0xFF) as u8;
        // SAFETY：同 write_pattern（volatile 读）。
        let got = unsafe { core::ptr::read_volatile((client::BLK_BUF_VA + i) as *const u8) };
        if got != expect {
            return false;
        }
    }
    true
}

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-blktest: boot at VA 0x40000000 (M2 /bin command app, D52)\n");
    }
    let hpa = client::wait_go();
    if hpa == 0 {
        putstr("blktest -> no W block HPA (GO extension missing)\n");
        exit_protocol();
    }
    // 1. 确定性模式 → 2. blk write（W 块 → RAM disk 块 42）。
    write_pattern();
    let err = client::blk_io(CMD_WRITE, BLK_TEST_BLOCK, hpa, BLK_BUF_OFF);
    if err != ERR_SUCCESS {
        putstr("blktest write -> blk error ");
        putdec(err as usize);
        putstr(" (structured, not silent)\n");
        exit_protocol();
    }
    // 3. 破坏 → 4. blk read（RAM disk 块 42 → W 块）→ 5. 校验。
    corrupt_buffer();
    let err = client::blk_io(CMD_READ, BLK_TEST_BLOCK, hpa, BLK_BUF_OFF);
    if err != ERR_SUCCESS {
        putstr("blktest read -> blk error ");
        putdec(err as usize);
        putstr(" (structured, not silent)\n");
        exit_protocol();
    }
    if !verify_pattern() {
        let m = unsafe { core::ptr::read_volatile(client::BLK_BUF_VA as *const u32) };
        putstr("blktest -> MISMATCH (roundtrip corrupted, buf first4=0x");
        puthex(m as usize);
        putstr("), spin\n");
        loop {}
    }
    putstr("blktest -> read/write roundtrip byte-exact (block 42, 512B via service-blk shared-block data plane)\n");

    // 6. 越界块号负向（结构化错误）。
    let err = client::blk_io(CMD_READ, BLOCK_COUNT as u64, hpa, BLK_BUF_OFF);
    if err == ERR_OUT_OF_RANGE {
        putstr("blktest -> out-of-range block ");
        putdec(BLOCK_COUNT);
        putstr(" = structured OutOfRange\n");
    } else {
        putstr("blktest -> out-of-range unexpected err ");
        putdec(err as usize);
        putstr(", spin\n");
        loop {}
    }

    // 7. size 几何行。
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_SIZE;
    let serr = syscall::ipc_send(BLK_PID, msg);
    if serr != Error::Success {
        putstr("blktest size send failed err ");
        putdec(serr as usize);
        putstr("\n");
        exit_protocol();
    }
    let reply = client::wait_reply(BLK_PID, CMD_SIZE);
    if client::vu32(&reply, 4) != ERR_SUCCESS
        || client::vu64(&reply, 8) != BLOCK_COUNT as u64
        || client::vu64(&reply, 16) != BLOCK_SIZE as u64
    {
        putstr("blktest size -> mismatch, spin\n");
        loop {}
    }
    putstr("blktest -> size ok (");
    putdec(client::vu64(&reply, 8) as usize);
    putstr(" blocks x ");
    putdec(client::vu64(&reply, 16) as usize);
    putstr("B)\n");
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-blktest");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
