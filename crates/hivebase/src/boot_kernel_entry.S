# ScriptOS formal raw-slot kernel entry/trap path.
#
# This file intentionally does not use GuestContext, CURRENT_GUESTS, HOST_FRAMES or
# run_rotation. sscratch contains the execution-record-embedded BootKernelTrapFrame.

    .section .text.boot_kernel_entry, "ax"
    .balign 4
    .option push
    .option arch,+h
    .option norelax

    .globl _enter_formal_boot_kernel
    .type _enter_formal_boot_kernel, @function
_enter_formal_boot_kernel:
    # This entry never returns to its boot caller. Guest traps start from the full HS stack,
    # not the abandoned source/materialization frames below the current boot sp.
    la      t1, _stack_top
    sd      t1, 0x158(a0)
    sd      ra, 0x160(a0)
    sd      gp, 0x168(a0)
    sd      tp, 0x170(a0)
    sd      s0, 0x178(a0)
    sd      s1, 0x180(a0)
    sd      s2, 0x188(a0)
    sd      s3, 0x190(a0)
    sd      s4, 0x198(a0)
    sd      s5, 0x1a0(a0)
    sd      s6, 0x1a8(a0)
    sd      s7, 0x1b0(a0)
    sd      s8, 0x1b8(a0)
    sd      s9, 0x1c0(a0)
    sd      s10, 0x1c8(a0)
    sd      s11, 0x1d0(a0)
    csrr    t1, sstatus
    sd      t1, 0x1d8(a0)
    # Unlike the replicated VS CSRs, these registers are shared with the HS continuation.
    csrr    t1, scounteren
    sd      t1, 0x218(a0)
    csrr    t1, senvcfg
    sd      t1, 0x220(a0)

    mv      t0, a0
    la      t1, _boot_kernel_trap_entry
    csrw    stvec, t1
    # The common restore below publishes this record's hgatp after the generation owner
    # completed its VMID-scoped local HFENCE.GVMA and active/resident transition.
    # Clear only the formal VS timer injection bit; preserve unrelated pending interrupts.
    csrr    t1, hvip
    li      t2, 0x40
    not     t2, t2
    and     t1, t1, t2
    csrw    hvip, t1
    sd      t1, 0x1f0(t0)      # Initial SYSTEM pending state in its original execution frame.
    li      t1, (2 << 32) | 0x180  # VSXL=64, SPV=1, SPVP=1; never reserved VSXL=0.
    csrw    hstatus, t1
    li      t1, 0x120           # SPP=1, SIE=0, SPIE=1: sret re-enables HS STIP delivery.
    csrw    sstatus, t1
    ld      t1, 0x100(t0)
    csrw    sepc, t1
    ld      t1, 0x108(t0)
    csrw    vsstatus, t1
    ld      t1, 0x110(t0)
    csrw    vsatp, t1
    ld      t1, 0x118(t0)
    csrw    vstvec, t1
    ld      t1, 0x120(t0)
    csrw    vsie, t1
    ld      t1, 0x128(t0)
    csrw    vsscratch, t1
    ld      t1, 0x130(t0)
    csrw    vsepc, t1
    ld      t1, 0x1f8(t0)
    csrw    vscause, t1
    ld      t1, 0x200(t0)
    csrw    vstval, t1
    csrw    sscratch, t0
    # x10..x17 are the exact bootstrap ABI register image. In v1 they carry decision vHart,
    # image/stack/VS-table group bases, revision, zero features and zero extension reservation.
    j       _restore_formal_boot_kernel

    .size _enter_formal_boot_kernel, . - _enter_formal_boot_kernel

    # stvec.BASE is four-byte aligned even when preceding instructions use the C extension.
    .balign 4
    .globl _boot_kernel_trap_entry
    .type _boot_kernel_trap_entry, @function
_boot_kernel_trap_entry:
    csrrw   t0, sscratch, t0
    beqz    t0, _formal_boot_kernel_fail
    sd      x1, 0x008(t0)
    sd      x2, 0x010(t0)
    sd      x3, 0x018(t0)
    sd      x4, 0x020(t0)
    sd      x6, 0x030(t0)
    sd      x7, 0x038(t0)
    sd      x8, 0x040(t0)
    sd      x9, 0x048(t0)
    sd      x10, 0x050(t0)
    sd      x11, 0x058(t0)
    sd      x12, 0x060(t0)
    sd      x13, 0x068(t0)
    sd      x14, 0x070(t0)
    sd      x15, 0x078(t0)
    sd      x16, 0x080(t0)
    sd      x17, 0x088(t0)
    sd      x18, 0x090(t0)
    sd      x19, 0x098(t0)
    sd      x20, 0x0a0(t0)
    sd      x21, 0x0a8(t0)
    sd      x22, 0x0b0(t0)
    sd      x23, 0x0b8(t0)
    sd      x24, 0x0c0(t0)
    sd      x25, 0x0c8(t0)
    sd      x26, 0x0d0(t0)
    sd      x27, 0x0d8(t0)
    sd      x28, 0x0e0(t0)
    sd      x29, 0x0e8(t0)
    sd      x30, 0x0f0(t0)
    sd      x31, 0x0f8(t0)
    csrr    t1, sscratch
    sd      t1, 0x028(t0)
    csrr    t1, sepc
    sd      t1, 0x100(t0)
    csrr    t1, vsstatus
    sd      t1, 0x108(t0)
    csrr    t1, vsatp
    sd      t1, 0x110(t0)
    csrr    t1, vstvec
    sd      t1, 0x118(t0)
    csrr    t1, vsie
    sd      t1, 0x120(t0)
    csrr    t1, vsscratch
    sd      t1, 0x128(t0)
    csrr    t1, vsepc
    sd      t1, 0x130(t0)
    # The guest's last VS trap is independent of this HS trap's scause/stval.
    csrr    t1, vscause
    sd      t1, 0x1f8(t0)
    csrr    t1, vstval
    sd      t1, 0x200(t0)
    csrr    t1, scounteren
    sd      t1, 0x208(t0)
    csrr    t1, senvcfg
    sd      t1, 0x210(t0)
    csrr    t1, hvip
    sd      t1, 0x1f0(t0)      # Pending state belongs to this actual interrupted local.

    # All guest GPRs are saved. Capture the hardware origin before loading host sstatus.
    # A physical IRQ can interrupt VU as well as VS; guest vsstatus.SPP is not this fact.
    csrr    t1, hstatus
    andi    t1, t1, 0x80
    beqz    t1, _formal_boot_kernel_fail
    csrr    t1, sstatus
    andi    t1, t1, 0x100
    sd      t1, 0x1e0(t0)

    # Restore the exact HS continuation before the Rust trap owner selects the resume frame.
    ld      t1, 0x218(t0)
    csrw    scounteren, t1
    ld      t1, 0x220(t0)
    csrw    senvcfg, t1
    ld      sp, 0x158(t0)
    ld      ra, 0x160(t0)
    ld      gp, 0x168(t0)
    ld      tp, 0x170(t0)
    ld      s0, 0x178(t0)
    ld      s1, 0x180(t0)
    ld      s2, 0x188(t0)
    ld      s3, 0x190(t0)
    ld      s4, 0x198(t0)
    ld      s5, 0x1a0(t0)
    ld      s6, 0x1a8(t0)
    ld      s7, 0x1b0(t0)
    ld      s8, 0x1b8(t0)
    ld      s9, 0x1c0(t0)
    ld      s10, 0x1c8(t0)
    ld      s11, 0x1d0(t0)
    ld      t1, 0x1d8(t0)
    csrw    sstatus, t1
    li      t1, 0x2
    csrc    sstatus, t1         # no nested HS interrupt while sscratch holds guest t0.
    csrw    sscratch, zero      # any HS fault in the handler fails closed, never treats guest t0 as a frame.
    mv      a0, t0
    csrr    a1, scause
    csrr    a2, sepc
    csrr    a3, stval
    csrr    a4, htval
    call    boot_kernel_trap_handle
    beqz    a0, _formal_boot_kernel_fail
    mv      t0, a0
    j       _restore_formal_boot_kernel

    .size _boot_kernel_trap_entry, . - _boot_kernel_trap_entry

    .type _formal_boot_kernel_fail, @function
_formal_boot_kernel_fail:
    csrw    sscratch, zero
    j       _formal_boot_kernel_fail

    .size _formal_boot_kernel_fail, . - _formal_boot_kernel_fail

    .globl _restore_formal_boot_kernel
    .type _restore_formal_boot_kernel, @function
_restore_formal_boot_kernel:
    # The Rust trap owner selects the exact record to resume. Restore its VMID/root before
    # any guest CSR or pending interrupt belonging to that record is made live.
    ld      t1, 0x148(t0)
    csrw    hgatp, t1
    ld      t1, 0x1f0(t0)
    andi    t1, t1, 0x444      # VSSIP channel hint, VSTIP and VSEIP belong to the saved local.
    csrr    t2, hvip
    li      t3, 0x444
    not     t3, t3
    and     t2, t2, t3         # Preserve unrelated live virtual interrupt bits.
    or      t1, t1, t2
    csrw    hvip, t1
    ld      t2, 0x1e0(t0)       # Trusted hardware SPP, or first-entry VS from initialize().
    li      t1, (2 << 32) | 0x80 # VSXL=64, SPV=1; SPVP follows the saved guest privilege.
    or      t1, t1, t2
    csrw    hstatus, t1
    ori     t1, t2, 0x20        # SPP=interrupted mode, SIE=0, SPIE=1; no VU-to-VS promotion.
    csrw    sstatus, t1
    ld      t1, 0x100(t0)
    csrw    sepc, t1
    ld      t1, 0x108(t0)
    csrw    vsstatus, t1
    ld      t1, 0x110(t0)
    csrw    vsatp, t1
    ld      t1, 0x118(t0)
    csrw    vstvec, t1
    ld      t1, 0x120(t0)
    csrw    vsie, t1
    ld      t1, 0x128(t0)
    csrw    vsscratch, t1
    ld      t1, 0x130(t0)
    csrw    vsepc, t1
    ld      t1, 0x1f8(t0)
    csrw    vscause, t1
    ld      t1, 0x200(t0)
    csrw    vstval, t1
    # The common restore covers both first entry (zero) and this local's trap return.
    ld      t1, 0x208(t0)
    csrw    scounteren, t1
    ld      t1, 0x210(t0)
    csrw    senvcfg, t1
    csrw    sscratch, t0
    ld      x1, 0x008(t0)
    ld      x2, 0x010(t0)
    ld      x3, 0x018(t0)
    ld      x4, 0x020(t0)
    ld      x6, 0x030(t0)
    ld      x7, 0x038(t0)
    ld      x8, 0x040(t0)
    ld      x9, 0x048(t0)
    ld      x10, 0x050(t0)
    ld      x11, 0x058(t0)
    ld      x12, 0x060(t0)
    ld      x13, 0x068(t0)
    ld      x14, 0x070(t0)
    ld      x15, 0x078(t0)
    ld      x16, 0x080(t0)
    ld      x17, 0x088(t0)
    ld      x18, 0x090(t0)
    ld      x19, 0x098(t0)
    ld      x20, 0x0a0(t0)
    ld      x21, 0x0a8(t0)
    ld      x22, 0x0b0(t0)
    ld      x23, 0x0b8(t0)
    ld      x24, 0x0c0(t0)
    ld      x25, 0x0c8(t0)
    ld      x26, 0x0d0(t0)
    ld      x27, 0x0d8(t0)
    ld      x28, 0x0e0(t0)
    ld      x29, 0x0e8(t0)
    ld      x30, 0x0f0(t0)
    ld      x31, 0x0f8(t0)
    ld      x5, 0x028(t0)
    sret

    .size _restore_formal_boot_kernel, . - _restore_formal_boot_kernel

    .option pop
