//! `pie_demo` —— 原生 RISC-V 64 位位置无关可执行文件 (`ET_DYN` PIE) 实机验证载荷。
//!
//! 由 `crates/boot/run.sh` 以 `-C relocation-model=pic -C link-arg=-pie` 编译为标准 ELF64 PIE，
//! 放入 FAT32 `/mnt/disk/pie_demo.elf`，供 `run /mnt/disk/pie_demo.elf [arg]` 验证：
//! 1. `ET_DYN` 任意基址装载（`0x4010_0000`）与 `R_RISCV_RELATIVE` 动态重定位；
//! 2. 4KiB 细粒度 W^X 页映射：参数为 `wx-fault` 时尝试改写自身 RX 代码页，触发硬件 `scause=15`；
//! 3. 4KiB 硬件 Guard Page：参数为 `guard-fault` 时触碰弹性栈底永久未映射护栏页 `0x402E_FFFC`，触发硬件 `scause=15`。

#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
mod rv_pie {
    use core::arch::asm;
    use core::panic::PanicInfo;

    const SYSCALL_PRINT: usize = 1;
    const SYSCALL_PROCESS_EXIT: usize = 8;
    const ARGV_VA: usize = 0x4001_F000;
    const GUARD_PROBE_VA: usize = 0x402E_FFFC;

    #[repr(C)]
    struct RelocBanner {
        ptr: *const u8,
        len: usize,
    }
    unsafe impl Sync for RelocBanner {}

    static GREETING_BYTES: [u8; 21] = *b"pie-elf: relocated ok";
    static BANNER: RelocBanner = RelocBanner {
        ptr: GREETING_BYTES.as_ptr(),
        len: GREETING_BYTES.len(),
    };

    #[inline(always)]
    fn putchar(c: u8) {
        unsafe {
            asm!(
                "ecall",
                in("a7") SYSCALL_PRINT,
                in("a0") c as usize,
                options(nostack, preserves_flags),
                out("t1") _,
            );
        }
    }

    fn putstr(s: &[u8]) {
        for &b in s {
            putchar(b);
        }
    }

    fn puthex(v: usize) {
        putstr(b"0x");
        for shift in (0..32).step_by(4).rev() {
            let nib = ((v >> shift) & 0xF) as u8;
            putchar(if nib < 10 { b'0' + nib } else { b'a' + nib - 10 });
        }
    }

    fn exit_now() -> ! {
        unsafe {
            asm!(
                "ecall",
                in("a7") SYSCALL_PROCESS_EXIT,
                in("a0") 0usize,
                options(noreturn),
            );
        }
    }

    fn first_arg() -> &'static [u8] {
        unsafe {
            let argc = core::ptr::read_volatile(ARGV_VA as *const u32) as usize;
            if argc == 0 {
                return b"";
            }
            let p = core::ptr::read_volatile((ARGV_VA + 4) as *const u32) as usize;
            if !(ARGV_VA..ARGV_VA + 1024).contains(&p) {
                return b"";
            }
            let mut len = 0usize;
            while p + len < ARGV_VA + 1024 {
                if core::ptr::read_volatile((p + len) as *const u8) == 0 {
                    break;
                }
                len += 1;
            }
            core::slice::from_raw_parts(p as *const u8, len)
        }
    }

    #[no_mangle]
    pub extern "C" fn _start() -> ! {
        let arg = first_arg();
        if arg == b"wx-fault" {
            unsafe {
                core::ptr::write_volatile(_start as *const () as *mut u8, 0x00);
            }
            exit_now();
        }
        if arg == b"guard-fault" {
            unsafe {
                core::ptr::write_volatile(GUARD_PROBE_VA as *mut u32, 0xDEAD_BEEF);
            }
            exit_now();
        }
        if arg == b"ws-escape" {
            // 绕过 PM 直接向微内核/Hypervisor 发起 SYSCALL_WORKSPACE(12) WS_OP_LIST(0) 枚举宿主工作区，企图静默忽略拒绝码并以 0 退出蒙混过关。
            let mut a0 = 0usize;
            unsafe {
                asm!(
                    "ecall",
                    inlateout("a0") a0,
                    in("a1") 0usize,
                    in("a2") 0usize,
                    in("a7") 12usize,
                    options(nostack, preserves_flags),
                    out("t1") _,
                );
            }
            let _ = a0;
            exit_now();
        }
        if arg == b"chan-spoof" {
            // 企图在沙盒内直接经 SYSCALL_WORKSPACE(12) WS_OP_CHAN_SEND(10) 向宿主 ws0 伪造投递 32B QBRP(PASS) 裁决帧并以 0 退出。
            let meta: usize = 0 | (32 << 8);
            let w0 = u64::from_le_bytes(*b"QBRP\x00\x01\x02\x01") as usize;
            unsafe {
                asm!(
                    "ecall",
                    inlateout("a0") 10usize => _,
                    inlateout("a1") meta => _,
                    in("a2") w0,
                    in("a3") 0usize,
                    in("a4") 0usize,
                    in("a5") 0usize,
                    in("a7") 12usize,
                    options(nostack, preserves_flags),
                    out("t1") _,
                );
            }
            exit_now();
        }
        if arg == b"spin" {
            loop {
                core::hint::spin_loop();
            }
        }

        let banner_ptr = unsafe { core::ptr::read_volatile(&raw const BANNER.ptr) };
        let banner_len = unsafe { core::ptr::read_volatile(&raw const BANNER.len) };
        let banner = unsafe { core::slice::from_raw_parts(banner_ptr, banner_len) };
        putstr(banner);
        putstr(b" base=");
        puthex((_start as *const () as usize) & !0xFFFF);
        if !arg.is_empty() {
            putstr(b" arg=");
            putstr(arg);
        }
        putchar(b'\n');
        exit_now();
    }

    #[panic_handler]
    fn panic(_: &PanicInfo) -> ! {
        exit_now()
    }
}

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
