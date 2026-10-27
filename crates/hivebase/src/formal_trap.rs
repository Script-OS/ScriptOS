//! Fail-closed HS bootstrap trap boundary for the formal raw-slot artifact.
//!
//! The legacy guest trap router is intentionally absent from this build. The private kernel entry
//! installs its own provenance-checking vector immediately before VS-Bare entry.

use core::arch::global_asm;

use crate::csr;

const HEDELEG_FORMAL_BOOT: usize = (1 << 2) | (1 << 8) | (1 << 12) | (1 << 13) | (1 << 15);
const HIDELEG_VSEIP: usize = 1 << 10;
const HIDELEG_VSTIP: usize = 1 << 6;
const HIDELEG_VSSIP: usize = 1 << 2;
const HIDELEG_FORMAL_BOOT: usize = HIDELEG_VSTIP | HIDELEG_VSEIP | HIDELEG_VSSIP;
const HVIP_VSSIP: usize = 1 << 2;
const HVIP_VSTIP: usize = 1 << 6;
const HVIP_VSEIP: usize = 1 << 10;
const SIE_STIE: usize = 1 << 5;
const SIE_SEIE: usize = 1 << 9;
const HCOUNTEREN_TM: usize = 1 << 1;

const fn exact_formal_hideleg() -> usize {
    HIDELEG_FORMAL_BOOT
}

const fn exact_formal_sie() -> usize {
    SIE_STIE | SIE_SEIE
}

const fn exact_formal_hcounteren() -> usize {
    HCOUNTEREN_TM
}

const fn clear_private_hvip_bits(pending: usize) -> usize {
    pending & !(HVIP_VSTIP | HVIP_VSEIP | HVIP_VSSIP)
}

global_asm!(
    r#"
    .section .text.formal_bootstrap_trap, "ax"
    .balign 4
    .globl _formal_bootstrap_trap
    .type _formal_bootstrap_trap, @function
_formal_bootstrap_trap:
    csrw sscratch, zero
    call formal_bootstrap_trap
1:
    wfi
    j 1b
    .size _formal_bootstrap_trap, . - _formal_bootstrap_trap
"#
);

extern "C" {
    fn _formal_bootstrap_trap();
}

pub(crate) fn configure() {
    csr::write_stvec(_formal_bootstrap_trap as usize);
    csr::write_stimecmp(usize::MAX);
    csr::write_hedeleg(HEDELEG_FORMAL_BOOT);
    csr::write_hideleg(exact_formal_hideleg());
    // hvip shares interrupt-pending state on the target platform.  The formal bootstrap
    // boundary may clear only its private VS timer/external/channel bits and must preserve unrelated
    // pending bits. Physical supervisor external interrupt (bit9) stays undelegated and is
    // handled by the HS decision-hart trap gate with nested HS interrupts disabled.
    csr::write_hvip(clear_private_hvip_bits(csr::read_hvip()));
    csr::write_hcounteren(exact_formal_hcounteren());
    csr::write_sie(exact_formal_sie());
    csr::write_sstatus(csr::read_sstatus() & !0x2);
}

#[no_mangle]
extern "C" fn formal_bootstrap_trap() -> ! {
    crate::console::putstr_emergency(
        "[hivebase] formal HS bootstrap trap before private entry; halting\n",
    );
    crate::console::halt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formal_hideleg_delegates_only_virtual_timer_external_and_channel_interrupts() {
        let hideleg = exact_formal_hideleg();
        assert_ne!(hideleg & HIDELEG_VSTIP, 0);
        assert_ne!(hideleg & HIDELEG_VSEIP, 0);
        assert_ne!(hideleg & HIDELEG_VSSIP, 0);
        assert_eq!(hideleg & (1 << 9), 0);
        assert_eq!(hideleg & !HIDELEG_FORMAL_BOOT, 0);
    }

    #[test]
    fn exact_formal_csr_masks_drop_unknown_and_physical_external_bits() {
        let hideleg = exact_formal_hideleg();
        let sie = exact_formal_sie();
        let hcounteren = exact_formal_hcounteren();
        assert_eq!(hideleg, HIDELEG_FORMAL_BOOT);
        assert_eq!(hideleg & (1 << 9), 0);
        assert_eq!(sie, SIE_STIE | SIE_SEIE);
        assert_eq!(sie & !exact_formal_sie(), 0);
        assert_eq!(hcounteren, HCOUNTEREN_TM);
    }

    #[test]
    fn clear_private_hvip_bits_preserves_non_private_pending_bits() {
        let pending = (1 << 1) | HVIP_VSTIP | HVIP_VSEIP | HVIP_VSSIP | (1 << 13);
        assert_eq!(clear_private_hvip_bits(pending), (1 << 1) | (1 << 13));
    }
}
