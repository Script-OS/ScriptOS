//! CSR 访问原语（HS 模式执行）。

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

define_csr_write!(write_stvec, "stvec");
define_csr_write!(write_hgatp, "hgatp");
define_csr_write!(write_hedeleg, "hedeleg");
define_csr_write!(write_hideleg, "hideleg");
define_csr_read!(read_hvip, "hvip");
define_csr_write!(write_hvip, "hvip");
define_csr_write!(write_hcounteren, "hcounteren");
define_csr_read!(read_time, "time");
define_csr_read!(read_sstatus, "sstatus");
define_csr_write!(write_sstatus, "sstatus");
define_csr_read!(read_sip, "sip");
define_csr_write!(write_stimecmp, "stimecmp");
