//! Shared native formal bootstrap body for C3 and M1 local kernel inputs.
//!
//! Both thin binaries provide `crate::kernel_input()`. It preserves
//! the existing entry ABI, validation, page-table publication, relocation checks, and runtime handoff.

use core::arch::{asm, global_asm};
use core::mem::{align_of, offset_of, size_of};
use core::panic::PanicInfo;

use shared::boot_kernel::KernelBootstrapEntryRegisters;
use shared::boot_private_handoff::{
    BootPrivateHandoffPage, HandoffOperation, HandoffOwner, HandoffStatus,
    BOOT_PRIVATE_CONTROL_WINDOW_BASE, BOOT_PRIVATE_HANDOFF_PAGE_BYTES,
    BOOT_PRIVATE_SOURCE_WINDOW_BASE, BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES,
};
use sos_kernel::boot_generation::{AuthenticatedBootBundle, ManifestBootRootPolicy};
use sos_kernel::formal_bootstrap::{
    validate_live_relocations, FormalBootstrapError, FormalBootstrapMachineState,
    RelocatedBootstrapReceipt,
};

#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct FormalEntrySnapshot {
    words: [u64; 8],
    entry_pc: u64,
    initial_sp: u64,
    vsatp: u64,
    vsstatus: u64,
    vsie: u64,
    vstvec: u64,
    vsscratch: u64,
    fact_slot: u64,
    reserved: u64,
    rela_start: u64,
    rela_end: u64,
    got_start: u64,
    got_end: u64,
    data_start: u64,
    data_end: u64,
    image_start: u64,
    image_end: u64,
}

#[derive(Clone, Copy)]
#[repr(C)]
struct FormalBootstrapRootFact {
    version: u64,
    root_gpa: u64,
    vsatp: u64,
    used_table_pages: u64,
    arena_bytes: u64,
    group_bases: [u64; 3],
    table_digest: [u8; 32],
    kernel_binding_digest: [u8; 32],
}

#[repr(C, align(16))]
struct FormalBootstrapRootFactSlot {
    published: u64,
    reserved: u64,
    fact: FormalBootstrapRootFact,
}

const _: () = {
    assert!(size_of::<FormalEntrySnapshot>() == 208);
    assert!(offset_of!(FormalEntrySnapshot, words) == 0);
    assert!(offset_of!(FormalEntrySnapshot, entry_pc) == 64);
    assert!(offset_of!(FormalEntrySnapshot, initial_sp) == 72);
    assert!(offset_of!(FormalEntrySnapshot, vsatp) == 80);
    assert!(offset_of!(FormalEntrySnapshot, vsstatus) == 88);
    assert!(offset_of!(FormalEntrySnapshot, vsie) == 96);
    assert!(offset_of!(FormalEntrySnapshot, vstvec) == 104);
    assert!(offset_of!(FormalEntrySnapshot, vsscratch) == 112);
    assert!(offset_of!(FormalEntrySnapshot, fact_slot) == 120);
    assert!(offset_of!(FormalEntrySnapshot, reserved) == 128);
    assert!(offset_of!(FormalEntrySnapshot, rela_start) == 136);
    assert!(offset_of!(FormalEntrySnapshot, rela_end) == 144);
    assert!(offset_of!(FormalEntrySnapshot, got_start) == 152);
    assert!(offset_of!(FormalEntrySnapshot, got_end) == 160);
    assert!(offset_of!(FormalEntrySnapshot, data_start) == 168);
    assert!(offset_of!(FormalEntrySnapshot, data_end) == 176);
    assert!(offset_of!(FormalEntrySnapshot, image_start) == 184);
    assert!(offset_of!(FormalEntrySnapshot, image_end) == 192);
};

global_asm!(
    include_str!("formal_entry.S"),
    snapshot_bytes = const size_of::<FormalEntrySnapshot>(),
    words_offset = const offset_of!(FormalEntrySnapshot, words),
    pc_offset = const offset_of!(FormalEntrySnapshot, entry_pc),
    sp_offset = const offset_of!(FormalEntrySnapshot, initial_sp),
    satp_offset = const offset_of!(FormalEntrySnapshot, vsatp),
    status_offset = const offset_of!(FormalEntrySnapshot, vsstatus),
    entry_vsstatus = const shared::boot_kernel::KERNEL_BOOTSTRAP_ENTRY_VSSTATUS,
    sie_offset = const offset_of!(FormalEntrySnapshot, vsie),
    stvec_offset = const offset_of!(FormalEntrySnapshot, vstvec),
    sscratch_offset = const offset_of!(FormalEntrySnapshot, vsscratch),
    fact_slot_offset = const offset_of!(FormalEntrySnapshot, fact_slot),
    reserved_offset = const offset_of!(FormalEntrySnapshot, reserved),
    rela_start_offset = const offset_of!(FormalEntrySnapshot, rela_start),
    rela_end_offset = const offset_of!(FormalEntrySnapshot, rela_end),
    got_start_offset = const offset_of!(FormalEntrySnapshot, got_start),
    got_end_offset = const offset_of!(FormalEntrySnapshot, got_end),
    data_start_offset = const offset_of!(FormalEntrySnapshot, data_start),
    data_end_offset = const offset_of!(FormalEntrySnapshot, data_end),
    image_start_offset = const offset_of!(FormalEntrySnapshot, image_start),
    image_end_offset = const offset_of!(FormalEntrySnapshot, image_end),
    fact_slot_bytes = const size_of::<FormalBootstrapRootFactSlot>(),
);
global_asm!(
    include_str!("formal_trap.S"),
    context_offset = const sos_kernel::formal_runtime::FORMAL_CURRENT_CONTEXT_OFFSET,
    stack_top_offset = const sos_kernel::formal_runtime::FORMAL_CURRENT_STACK_TOP_OFFSET,
    idle_stack_top_offset = const sos_kernel::formal_runtime::FORMAL_KERNEL_IDLE_STACK_TOP_OFFSET,
    terminal_scratch_offset = const sos_kernel::formal_runtime::FORMAL_TERMINAL_SCRATCH_OFFSET,
    terminal_scratch_state_offset = const sos_kernel::formal_runtime::FORMAL_TERMINAL_SCRATCH_STATE_OFFSET,
    terminal_scratch_bytes = const sos_kernel::formal_runtime::FORMAL_TERMINAL_SCRATCH_BYTES,
    terminal_scratch_align = const sos_kernel::formal_runtime::FORMAL_TERMINAL_SCRATCH_ALIGN,
    terminal_scratch_armed_state = const sos_kernel::formal_runtime::FORMAL_TERMINAL_SCRATCH_ARMED_STATE,
    runtime_stack_bytes = const sos_kernel::formal_runtime::FORMAL_RUNTIME_KERNEL_STACK_BYTES,
    ipc_live_token_limit_bytes = const sos_kernel::formal_runtime::FORMAL_IPC_LIVE_TOKEN_LIMIT_BYTES,
    non_ipc_stack_reserve_bytes = const sos_kernel::formal_runtime::FORMAL_NON_IPC_STACK_RESERVE_BYTES,
    terminal_phase_a_live_token_bytes = const sos_kernel::formal_runtime::FORMAL_TERMINAL_PHASE_A_LIVE_TOKEN_BYTES,
    terminal_phase_b_live_token_bytes = const sos_kernel::formal_runtime::FORMAL_TERMINAL_PHASE_B_LIVE_TOKEN_BYTES,
    x1_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(1),
    x2_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(2),
    x3_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(3),
    x4_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(4),
    x5_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(5),
    x6_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(6),
    x7_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(7),
    x8_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(8),
    x9_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(9),
    x10_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(10),
    x11_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(11),
    x12_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(12),
    x13_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(13),
    x14_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(14),
    x15_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(15),
    x16_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(16),
    x17_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(17),
    x18_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(18),
    x19_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(19),
    x20_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(20),
    x21_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(21),
    x22_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(22),
    x23_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(23),
    x24_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(24),
    x25_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(25),
    x26_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(26),
    x27_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(27),
    x28_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(28),
    x29_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(29),
    x30_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(30),
    x31_offset = const sos_kernel::formal_runtime::formal_trap_register_offset(31),
    sepc_offset = const sos_kernel::formal_runtime::FORMAL_TRAP_SEPC_OFFSET,
    scause_offset = const sos_kernel::formal_runtime::FORMAL_TRAP_SCAUSE_OFFSET,
    stval_offset = const sos_kernel::formal_runtime::FORMAL_TRAP_STVAL_OFFSET,
);
global_asm!(include_str!("uaccess.S"));

#[no_mangle]
extern "C" fn formal_rust_entry(snapshot: *const FormalEntrySnapshot) -> ! {
    // SAFETY: `_start` passes its own aligned 208-byte frame inside the HiveBase-provisioned
    // bootstrap stack. Copying it once prevents later stack use from changing the entry facts.
    let snapshot = unsafe { snapshot.read() };
    if snapshot.reserved != 0
        || snapshot.fact_slot == 0
        || snapshot.fact_slot % align_of::<FormalBootstrapRootFactSlot>() as u64 != 0
    {
        fail();
    }
    let Some(registers) = KernelBootstrapEntryRegisters::from_words(snapshot.words) else {
        fail();
    };

    let mut presented_snapshot = [0u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES];
    for (index, byte) in presented_snapshot.iter_mut().enumerate() {
        // SAFETY: D123 reserves one canonical control page. This first complete volatile copy
        // ends the live mailbox view before parsing, bootstrap construction, or any SBH1 write.
        *byte = unsafe {
            (BOOT_PRIVATE_CONTROL_WINDOW_BASE as *const u8)
                .add(index)
                .read_volatile()
        };
    }
    let input = crate::kernel_input();
    // Digest verification and this binary's local approved input check precede every use of
    // snapshot-controlled source-window dimensions or bootstrap policy.
    let Ok(presented) = BootPrivateHandoffPage::parse_digest_verified(&presented_snapshot) else {
        fail();
    };
    let page = presented.page();
    if page.owner() != HandoffOwner::HiveBase
        || page.operation() != HandoffOperation::SourcePresented
        || page.status() != HandoffStatus::Success
        || page.sequence() != 1
        || page.message_digest() == [0; 32]
        || page.bundle_bytes() > BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES
        || page.source_window_bytes() > BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES
        || page.source_window_bytes() < page.bundle_bytes()
    {
        fail();
    }
    if let Err(error) = input.check_presented(page) {
        fail_bootstrap(error);
    }
    let policy = input
        .root_policy()
        .unwrap_or_else(|error| fail_bootstrap(error));
    let state = FormalBootstrapMachineState {
        registers,
        current_pc: snapshot.entry_pc,
        current_sp: snapshot.initial_sp,
        current_vsatp: snapshot.vsatp,
        current_vsstatus: snapshot.vsstatus,
        current_vsie: snapshot.vsie,
        current_vstvec: snapshot.vstvec,
        current_vsscratch: snapshot.vsscratch,
    };
    let (receipt, authenticated) = {
        let Ok(source_bytes) = usize::try_from(page.bundle_bytes()) else {
            fail();
        };
        // SAFETY: only the immutable SourcePresented snapshot supplies the short source view's
        // exact length. Its authenticated view is consumed by materialization before Freeze.
        let source = unsafe {
            core::slice::from_raw_parts(BOOT_PRIVATE_SOURCE_WINDOW_BASE as *const u8, source_bytes)
        };
        let prepared = input
            .prepare(source, &presented_snapshot, state)
            .unwrap_or_else(|error| fail_bootstrap(error));
        if !prepared.kernel_private_range_contains(
            snapshot.fact_slot,
            size_of::<FormalBootstrapRootFactSlot>() as u64,
        ) {
            fail();
        }
        let arena_bytes = prepared.page_table_bytes();
        let Ok(arena_words) = usize::try_from(arena_bytes / 8) else {
            fail();
        };
        let arena_gpa = prepared.page_table_base();
        // SAFETY: the signed plan, shared placement profile and exact capacity checks proved this
        // complete mapping is the sole zeroed BootstrapPageTables arena before exposing the slice.
        let arena = unsafe { core::slice::from_raw_parts_mut(arena_gpa as *mut u64, arena_words) };
        let authenticated = prepared.authenticated_bundle();
        let Ok(receipt) = prepared.commit_page_tables(arena_gpa, arena) else {
            fail();
        };
        (receipt, authenticated)
    };

    let relocated = validate_live_relocations(
        receipt,
        snapshot.rela_start,
        snapshot.rela_end,
        snapshot.got_start,
        snapshot.got_end,
        snapshot.data_start,
        snapshot.data_end,
        snapshot.image_start,
        snapshot.image_end,
    )
    .unwrap_or_else(|| fail());

    // SAFETY: the root is complete, its PTE pages are release-visible, current code/stack remain
    // identity mapped and `satp` is still Bare. The second fence invalidates translations after
    // the single v1 root publication.
    unsafe {
        asm!(
            "fence rw, rw",
            "sfence.vma x0, x0",
            "csrw satp, {root}",
            "sfence.vma x0, x0",
            root = in(reg) relocated.vsatp(),
            options(nostack)
        );
    }
    if read_satp() != relocated.vsatp() {
        fail();
    }
    formal_bootstrap_root_active(snapshot.fact_slot, relocated, authenticated, &presented_snapshot, &policy)
}

#[inline(never)]
fn formal_bootstrap_root_active(
    fact_slot: u64,
    receipt: RelocatedBootstrapReceipt,
    authenticated: AuthenticatedBootBundle<'_>,
    presented_snapshot: &[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
    policy: &ManifestBootRootPolicy<'static>,
) -> ! {
    let slot = fact_slot as *mut FormalBootstrapRootFactSlot;
    // SAFETY: `_start` supplied the aligned PC-relative address of its own zeroed BSS slot, and the
    // authenticated plan check above proved the whole slot lies in writable private kernel state.
    let published = unsafe { core::ptr::addr_of_mut!((*slot).published) };
    let reserved = unsafe { core::ptr::addr_of_mut!((*slot).reserved) };
    // SAFETY: the unique decision vHart is the only writer. `published` is written last and never
    // reset, so replay cannot overwrite the fact consumed by the next bootstrap stage. Reserved
    // storage is exact zero in v1; it is not an ignore-on-read compatibility surface.
    if unsafe { published.read_volatile() } != 0 || unsafe { reserved.read_volatile() } != 0 {
        fail();
    }
    let fact = FormalBootstrapRootFact {
        version: 1,
        root_gpa: receipt.root_gpa(),
        vsatp: receipt.vsatp(),
        used_table_pages: u64::from(receipt.used_table_pages()),
        arena_bytes: receipt.arena_bytes(),
        group_bases: receipt.group_bases(),
        table_digest: receipt.table_digest(),
        kernel_binding_digest: receipt.kernel_binding_digest(),
    };
    // SAFETY: the fact storage is private, correctly aligned and still unpublished. The hardware
    // release fence makes all fields visible before the one-way marker becomes observable to a
    // later bootstrap stage or another hart.
    unsafe { core::ptr::addr_of_mut!((*slot).fact).write_volatile(fact) };
    unsafe { asm!("fence rw, rw", options(nostack)) };
    unsafe { published.write_volatile(1) };
    sos_kernel::formal_runtime::boot_to_formal_first_vu(receipt, authenticated, presented_snapshot, policy)
}

fn read_satp() -> u64 {
    let value;
    // SAFETY: this is an observation of the current VS `satp`; it changes no machine state.
    unsafe { asm!("csrr {value}, satp", value = out(reg) value, options(nomem, nostack)) };
    value
}

// Keep the actual validation result observable in the original terminal loop. This is a
// debugger-only a0 value, not an admission receipt or a transport contract. In particular,
// malformed local input and other bootstrap failures must remain distinguishable
// after optimization, so that the native artifact really consumes its compiled local facts.
fn fail_bootstrap(error: FormalBootstrapError) -> ! {
    let diagnostic: u64 = match error {
        FormalBootstrapError::InvalidEntryRegisters => 1,
        FormalBootstrapError::NotVsBare => 2,
        FormalBootstrapError::InterruptStateNotQuiescent => 3,
        FormalBootstrapError::TrapStateNotQuiescent => 4,
        FormalBootstrapError::Handoff(_) => 5,
        FormalBootstrapError::WrongHandoffState => 6,
        FormalBootstrapError::MachinePolicyMismatch => 7,
        FormalBootstrapError::InvalidCompiledInput => 8,
        FormalBootstrapError::LocalSourceIdentityMismatch => 9,
        FormalBootstrapError::LocalRootPolicyMismatch => 10,
        FormalBootstrapError::LocalKernelBuildMismatch => 11,
        FormalBootstrapError::InvalidSourceWindow => 13,
        FormalBootstrapError::SourceLengthMismatch => 14,
        FormalBootstrapError::Bundle(_) => 15,
        FormalBootstrapError::BundleStructure(_) => 16,
        FormalBootstrapError::KernelPlan(_) => 17,
        FormalBootstrapError::KernelImageObjectMismatch => 18,
        FormalBootstrapError::PlacementOutsideMachinePolicy => 19,
        FormalBootstrapError::AddressOverflow => 20,
        FormalBootstrapError::EntryMismatch => 21,
        FormalBootstrapError::StackMismatch => 22,
        FormalBootstrapError::MappingOverlap => 23,
        FormalBootstrapError::PageTableArenaInvalid => 24,
        FormalBootstrapError::PageTableArenaNotZero => 25,
        FormalBootstrapError::PageTableConflict => 26,
    };
    // SAFETY: the existing terminal assembly loop does not read memory or overwrite a0.
    // No source address, authority, or page-table commit can escape through this register.
    unsafe { asm!("j formal_entry_fail", in("a0") diagnostic, options(nostack, noreturn)) }
}

fn fail() -> ! {
    extern "C" {
        fn formal_entry_fail() -> !;
    }
    // SAFETY: this artifact has no recovery or compatibility route; the assembly target is a
    // register-independent terminal loop.
    unsafe { formal_entry_fail() }
}

#[no_mangle]
extern "C" fn uaccess_fatal_hook(_scause: usize, _sepc: usize) -> ! {
    fail()
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    fail()
}
