//! 内核 CSR 访问原语（VS 模式可用的标准 S 级 CSR + rdtime）。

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
                    // 注意：不加 options(nomem)——CSR 写必须是内存序列化点。
                    // C2 实测：SUM 窗口（写 sstatus）后的用户内存 load 会被
                    // nomem 允许的指令重排提到 SUM 写之前 → load page fault。
                    options(nostack, preserves_flags)
                );
            }
        }
    };
}

define_csr_read!(read_sstatus, "sstatus");
define_csr_write!(write_sstatus, "sstatus");
define_csr_read!(read_sie, "sie");
define_csr_write!(write_sie, "sie");
define_csr_write!(write_stvec, "stvec");
define_csr_read!(read_sip, "sip");
define_csr_write!(write_sip, "sip");
define_csr_read!(read_satp, "satp");
define_csr_write!(write_satp, "satp");

/// 读 mtime（rdtime，Zicntr）：VS 可用（hivebase 已置 hcounteren.TM=1）。
#[inline]
pub fn rdtime() -> usize {
    let value: usize;
    unsafe {
        core::arch::asm!(
            "rdtime {value}",
            value = out(reg) value,
            options(nomem, nostack, preserves_flags)
        );
    }
    value
}
