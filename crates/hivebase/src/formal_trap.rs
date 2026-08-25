//! Fail-closed HS bootstrap trap boundary for the formal raw-slot artifact.
//!
//! The legacy guest trap router is intentionally absent from this build. The private kernel entry
//! installs its own provenance-checking vector immediately before VS-Bare entry.

use core::arch::global_asm;

use crate::csr;

const HEDELEG_FORMAL_BOOT: usize = (1 << 2) | (1 << 8) | (1 << 12) | (1 << 13) | (1 << 15);

global_asm!(
    r#"
    .section .text.formal_bootstrap_trap, "ax"
    .balign 4
    .globl _formal_bootstrap_trap
_formal_bootstrap_trap:
    csrw sscratch, zero
    call formal_bootstrap_trap
1:
    wfi
    j 1b
"#
);

extern "C" {
    fn _formal_bootstrap_trap();
}

pub(crate) fn configure() {
    csr::write_stvec(_formal_bootstrap_trap as usize);
    csr::write_stimecmp(usize::MAX);
    csr::write_hedeleg(HEDELEG_FORMAL_BOOT);
    csr::write_hideleg(0);
    csr::write_hvip(0);
    csr::write_hcounteren(1 << 1);
    csr::write_sstatus(csr::read_sstatus() & !0x2);
}

#[no_mangle]
extern "C" fn formal_bootstrap_trap() -> ! {
    crate::console::putstr_emergency(
        "[hivebase] formal HS bootstrap trap before private entry; halting\n",
    );
    crate::console::halt()
}
