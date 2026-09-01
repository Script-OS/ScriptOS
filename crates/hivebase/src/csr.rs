//! CSR 访问原语（含 H 扩展 CSR，HS 模式执行）。
//! 风格与 boot crate 一致：inline asm，0 行自研 SBI，不引入外部依赖。

macro_rules! define_csr_read {
    ($name:ident, $csr:literal) => {
        #[inline]
        pub fn $name() -> usize {
            let value: usize;
            unsafe {
                core::arch::asm!(
                    concat!("csrr {value}, ", $csr),
                    value = out(reg) value,
                    options(nomem, nostack, preserves_flags)
                );
            }
            value
        }
    };
}

macro_rules! define_csr_write {
    ($name:ident, $csr:literal) => {
        #[inline]
        pub fn $name(value: usize) {
            unsafe {
                core::arch::asm!(
                    concat!("csrw ", $csr, ", {value}"),
                    value = in(reg) value,
                    options(nomem, nostack, preserves_flags)
                );
            }
        }
    };
}

define_csr_read!(read_stvec, "stvec");
define_csr_read!(read_satp, "satp");
define_csr_write!(write_stvec, "stvec");
define_csr_read!(read_hgatp, "hgatp");
define_csr_write!(write_hgatp, "hgatp");
// C1（D30 定时器虚拟化）：hedeleg/hideleg/hvip/hcounteren 为 HS 可写 CSR（B1 平台事实③）
define_csr_write!(write_hedeleg, "hedeleg");
define_csr_read!(read_hideleg, "hideleg");
define_csr_write!(write_hideleg, "hideleg");
define_csr_read!(read_hvip, "hvip");
define_csr_write!(write_hvip, "hvip");
define_csr_read!(read_hcounteren, "hcounteren");
define_csr_write!(write_hcounteren, "hcounteren");
define_csr_read!(read_sie, "sie");
define_csr_write!(write_sie, "sie");
define_csr_read!(read_time, "time");
define_csr_read!(read_sstatus, "sstatus");
define_csr_write!(write_sstatus, "sstatus");
// D57（S2 preflight，2026-08-17）：stimecmp（Sstc 定时器比较寄存器）。
// HS 可写需 menvcfg.STCE=1——新固件（RustSBI Prototyper，rustsbi 0.4.1）已
// 置位，评估探针实证 HS 读写成功；QEMU 11 `-cpu rv64` 恒含 Sstc。
define_csr_write!(write_stimecmp, "stimecmp");
