//! Formal M1 raw-source entry compiled from the same approved post-ELF Manifest.

#![no_std]
#![no_main]

use core::arch::{asm, global_asm};
use core::panic::PanicInfo;

mod machine_generation {
    include!(env!("SCRIPTOS_M1_MACHINE_MANIFEST_RS"));
}

global_asm!(include_str!("../entry.S"));

#[no_mangle]
pub extern "C" fn rust_main(hartid: usize, dtb: usize) -> ! {
    if !hivebase::claim_init_hart(hartid) {
        hivebase::putstr_emergency(
            "[ScriptOS formal M1] unexpected secondary entry before typed boot publication\n",
        );
        halt();
    }
    hivebase::start_formal_with_dtb(dtb, machine_generation::manifest())
}

/// The assembly entry retains this symbol for a trap before HiveBase installs its formal vector.
#[no_mangle]
extern "C" fn trap_report(_cause: usize, _epc: usize) -> ! {
    hivebase::putstr_emergency("[ScriptOS formal M1] early HS trap; halting\n");
    halt()
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    let hart = hivebase::this_hart();
    if !hivebase::panic_try_own(hart) {
        halt();
    }
    hivebase::putstr_emergency("\n[ScriptOS formal M1] PANIC: ");
    if let Some(location) = info.location() {
        hivebase::putstr_emergency(location.file());
        hivebase::putstr_emergency(":");
        hivebase::putdec_emergency(location.line() as usize);
    } else {
        hivebase::putstr_emergency("unknown location");
    }
    hivebase::putstr_emergency("\n[ScriptOS formal M1] halting\n");
    halt()
}

fn halt() -> ! {
    loop {
        // SAFETY: the artifact is terminally fail-closed and owns no further transition.
        unsafe { asm!("wfi", options(nomem, nostack)) }
    }
}
