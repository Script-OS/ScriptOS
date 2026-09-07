//! Formal raw-slot artifact entry, kept separate from the frozen regression runtime.

use shared::machine_generation::MachineGenerationManifest;

/// Enter one compile-time D125 generation. There is no runtime mode or fallback parameter.
pub fn start_formal_with_dtb(dtb: usize, manifest: MachineGenerationManifest<'static, '_>) -> ! {
    initialize_formal_platform(dtb);
    crate::raw_boot::start_formal_generation(manifest)
}

// Inventory/frame-ledger initialization owns large temporary arrays. Release that frame before
// raw-source authentication/materialization begins on the same bounded HS boot stack.
#[inline(never)]
fn initialize_formal_platform(dtb: usize) {
    crate::console::putstr("\n[hivebase] formal raw-slot generation: initializing decision hart\n");
    crate::formal_trap::configure();
    crate::console::uart_enable_fifo();
    let inventory = crate::discover_and_adopt_platform(dtb);
    if crate::frames::init(inventory).is_err() {
        crate::console::putstr("[hivebase] formal D121 extent-ledger admission FAILED\n");
        crate::console::halt();
    }
    if crate::boot_reservation::init_qemu_virt(inventory).is_err() {
        crate::console::putstr("[hivebase] formal D124 boot-memory profile admission FAILED\n");
        crate::console::halt();
    }
}
