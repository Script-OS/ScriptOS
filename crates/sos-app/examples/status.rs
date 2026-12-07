#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

sos_app::entry!(status);

fn status() -> u32 {
    match sos_app::arg(0) {
        Some(b"fail") => {
            sos_app::write(b"status fail\n");
            37
        }
        Some(b"fault") => {
            sos_app::write(b"status fault\n");
            #[cfg(all(target_arch = "riscv64", target_os = "none"))]
            unsafe { core::arch::asm!("unimp", options(noreturn, nostack)) }
            #[cfg(all(target_arch = "wasm32", target_os = "none"))]
            core::arch::wasm32::unreachable();
            #[cfg(not(target_os = "none"))]
            std::process::abort();
        }
        _ => {
            sos_app::write(b"status ok\n");
            0
        }
    }
}

#[cfg(not(target_os = "none"))]
fn main() {
    std::process::exit(status() as i32);
}
