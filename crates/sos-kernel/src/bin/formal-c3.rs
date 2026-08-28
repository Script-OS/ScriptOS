//! Separate C3 formal SoS kernel artifact. It has no legacy `_start`, QEMU-loader image copy,
//! embedded process image, runtime mode selector or compatibility dispatcher.

#![no_std]
#![no_main]

use core::arch::{asm, global_asm};
use core::mem::{align_of, offset_of, size_of};
use core::panic::PanicInfo;

use shared::boot_kernel::KernelBootstrapEntryRegisters;
use shared::boot_private_handoff::{
    BootPrivateHandoffPage, BOOT_PRIVATE_CONTROL_WINDOW_BASE, BOOT_PRIVATE_HANDOFF_PAGE_BYTES,
    BOOT_PRIVATE_SOURCE_WINDOW_BASE,
};
use sos_kernel::formal_bootstrap::{
    prepare_formal_bootstrap, BootstrapVsRootReceipt, FormalBootstrapMachineState,
};

#[allow(dead_code)]
#[path = "../../../../machines/qemu-virt-m1-c3.rs"]
mod machine_generation;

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
    assert!(size_of::<FormalEntrySnapshot>() == 144);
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
};

global_asm!(
    include_str!("../formal_entry.S"),
    snapshot_bytes = const size_of::<FormalEntrySnapshot>(),
    words_offset = const offset_of!(FormalEntrySnapshot, words),
    pc_offset = const offset_of!(FormalEntrySnapshot, entry_pc),
    sp_offset = const offset_of!(FormalEntrySnapshot, initial_sp),
    satp_offset = const offset_of!(FormalEntrySnapshot, vsatp),
    status_offset = const offset_of!(FormalEntrySnapshot, vsstatus),
    sie_offset = const offset_of!(FormalEntrySnapshot, vsie),
    stvec_offset = const offset_of!(FormalEntrySnapshot, vstvec),
    sscratch_offset = const offset_of!(FormalEntrySnapshot, vsscratch),
    fact_slot_offset = const offset_of!(FormalEntrySnapshot, fact_slot),
    reserved_offset = const offset_of!(FormalEntrySnapshot, reserved),
    fact_slot_bytes = const size_of::<FormalBootstrapRootFactSlot>(),
);

#[no_mangle]
extern "C" fn formal_rust_entry(snapshot: *const FormalEntrySnapshot) -> ! {
    // SAFETY: `_start` passes its own aligned 144-byte frame inside the HiveBase-provisioned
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

    // SAFETY: D123 reserves these two exact SYSTEM-workspace apertures before entering SoS. The
    // control page is one canonical page; its verified bundle length bounds the source slice.
    let control = unsafe {
        core::slice::from_raw_parts(
            BOOT_PRIVATE_CONTROL_WINDOW_BASE as *const u8,
            BOOT_PRIVATE_HANDOFF_PAGE_BYTES,
        )
    };
    let Ok(presented) = BootPrivateHandoffPage::parse_digest_verified(control) else {
        fail();
    };
    let Ok(source_bytes) = usize::try_from(presented.page().bundle_bytes()) else {
        fail();
    };
    // SAFETY: the digest-verified control page supplies the exact initialized prefix length. The
    // formal consumer rechecks it against the bundle and source-window ceiling before any PTE.
    let source = unsafe {
        core::slice::from_raw_parts(BOOT_PRIVATE_SOURCE_WINDOW_BASE as *const u8, source_bytes)
    };

    let (machine_policy_digest, placement) = machine_generation::kernel_bootstrap_policy();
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
    let Ok(prepared) =
        prepare_formal_bootstrap(source, control, state, machine_policy_digest, placement)
    else {
        fail();
    };
    if !prepared.kernel_private_range_contains(
        snapshot.fact_slot,
        size_of::<FormalBootstrapRootFactSlot>() as u64,
    ) {
        fail();
    }
    let kernel_binding_digest = prepared.kernel_binding_digest();
    let group_bases = prepared.group_bases();

    let arena_bytes = prepared.page_table_bytes();
    let Ok(arena_words) = usize::try_from(arena_bytes / 8) else {
        fail();
    };
    let arena_gpa = registers.group_bases()[2];
    // SAFETY: the signed plan, shared placement profile and exact capacity checks proved this
    // complete mapping is the sole zeroed BootstrapPageTables arena before exposing the slice.
    let arena = unsafe { core::slice::from_raw_parts_mut(arena_gpa as *mut u64, arena_words) };
    let Ok(receipt) = prepared.commit_page_tables(arena_gpa, arena) else {
        fail();
    };

    // SAFETY: the root is complete, its PTE pages are release-visible, current code/stack remain
    // identity mapped and `satp` is still Bare. The second fence invalidates translations after
    // the single v1 root publication.
    unsafe {
        asm!(
            "fence rw, rw",
            "sfence.vma x0, x0",
            "csrw satp, {root}",
            "sfence.vma x0, x0",
            root = in(reg) receipt.vsatp(),
            options(nostack)
        );
    }
    if read_satp() != receipt.vsatp() {
        fail();
    }
    formal_bootstrap_root_active(
        snapshot.fact_slot,
        receipt,
        group_bases,
        kernel_binding_digest,
        registers.decision_vhart(),
    )
}

#[inline(never)]
fn formal_bootstrap_root_active(
    fact_slot: u64,
    receipt: BootstrapVsRootReceipt,
    group_bases: [u64; 3],
    kernel_binding_digest: [u8; 32],
    decision_vhart: u64,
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
        group_bases,
        table_digest: receipt.table_digest(),
        kernel_binding_digest,
    };
    // SAFETY: the fact storage is private, correctly aligned and still unpublished. The hardware
    // release fence makes all fields visible before the one-way marker becomes observable to a
    // later bootstrap stage or another hart.
    unsafe { core::ptr::addr_of_mut!((*slot).fact).write_volatile(fact) };
    unsafe { asm!("fence rw, rw", options(nostack)) };
    unsafe { published.write_volatile(1) };
    // The formal artifact owns exactly one production runtime graph. Its Process/Thread tables
    // contain only Native publication state; initialization imports the already validated v1
    // single-vHart ceiling but does not synthesize a generation, Process, PM fact, current-hart
    // projection or trap route. Until the raw generation producer is wired, the artifact
    // therefore remains deliberately terminal after this storage gate.
    if sos_kernel::formal_runtime::initialize_runtime_owner(decision_vhart).is_err() {
        fail();
    }
    fail()
}

fn read_satp() -> u64 {
    let value;
    // SAFETY: this is an observation of the current VS `satp`; it changes no machine state.
    unsafe { asm!("csrr {value}, satp", value = out(reg) value, options(nomem, nostack)) };
    value
}

fn fail() -> ! {
    extern "C" {
        fn formal_entry_fail() -> !;
    }
    // SAFETY: this artifact has no recovery or compatibility route; the assembly target is a
    // register-independent terminal loop.
    unsafe { formal_entry_fail() }
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    fail()
}
