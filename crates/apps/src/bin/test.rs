//! apps/bin/test —— Task M8-3：`test -f|-d|-z|-n <x>` / `test <a> =|!= <b>`。
//!
//! 证据行 `test … -> 0|1`；status 同值。`[` Deferred。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("../../entry.S"));

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::cmd::{arg, argc, exit_protocol_status, parse_test, TestErr, TestKind};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-test: boot at VA 0x40000000 (M8-3 /bin command app)\n");
    }
    client::wait_go();
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let n = unsafe { argc() };
    let mut argv = [""; 16];
    let mut i = 0usize;
    while i < n && i < 16 {
        // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
        argv[i] = unsafe { arg(i) }.unwrap_or("");
        i += 1;
    }
    let spec = match parse_test(&argv[..n]) {
        Ok(s) => s,
        Err(TestErr::Usage) => {
            putstr("test: usage: test -f|-d|-z|-n <x> | test <a> =|!= <b>\n");
            exit_protocol_status(1);
        }
    };
    let code = match spec.kind {
        TestKind::File | TestKind::Dir => {
            let path = argv[spec.a];
            let (err, kind, _, _) = client::vfs_stat(path);
            let ok = err == 0
                && if spec.kind == TestKind::File {
                    kind == 1
                } else {
                    kind == 2
                };
            if ok {
                0
            } else {
                1
            }
        }
        TestKind::Empty => {
            if argv[spec.a].is_empty() {
                0
            } else {
                1
            }
        }
        TestKind::Nonempty => {
            if argv[spec.a].is_empty() {
                1
            } else {
                0
            }
        }
        TestKind::Eq => {
            if argv[spec.a] == argv[spec.b] {
                0
            } else {
                1
            }
        }
        TestKind::Ne => {
            if argv[spec.a] != argv[spec.b] {
                0
            } else {
                1
            }
        }
    };
    putstr("test");
    let mut j = 0usize;
    while j < n {
        putstr(" ");
        putstr(argv[j]);
        j += 1;
    }
    putstr(" -> ");
    putdec(code);
    putstr("\n");
    exit_protocol_status(code as u32)
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-test");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
