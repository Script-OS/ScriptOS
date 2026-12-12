//! 在同一进程内写入并读回给定文件，可在读回后触发故障，供包生命周期验收。
#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

use sos_app::{arg, fs, write};

sos_app::entry!(probe);

fn number(n: u32) {
    if n >= 10 {
        number(n / 10);
    }
    write(&[b'0' + (n % 10) as u8]);
}

fn probe() -> u32 {
    let Some(path) = arg(0) else { return 1 };
    let value = arg(1);
    let mut buf = [0; 128];
    let (operation, result) = match value {
        Some(b"--list") => (&b"list "[..], fs::list(path, &mut buf)),
        Some(value) => (
            &b"set "[..],
            fs::write(path, value).and_then(|_| fs::read(path, &mut buf)),
        ),
        None => (&b"get "[..], fs::read(path, &mut buf)),
    };
    write(operation);
    write(path);
    match result {
        Ok(len) => {
            let Some(bytes) = buf.get(..len) else {
                return 1;
            };
            write(b" = ");
            write(bytes);
            write(b"\n");
        }
        Err(err) => {
            write(b" error ");
            number(err);
            write(b"\n");
            return err;
        }
    }
    if arg(2) == Some(b"lease") {
        loop {
            if let Err(err) = fs::read(path, &mut buf) {
                write(b"expiry ");
                write(path);
                write(b" error ");
                number(err);
                write(b"\n");
                return err;
            }
        }
    }
    if arg(2) == Some(b"fault") {
        #[cfg(all(target_arch = "riscv64", target_os = "none"))]
        unsafe {
            core::arch::asm!("unimp", options(noreturn, nostack))
        }
        #[cfg(all(target_arch = "wasm32", target_os = "none"))]
        core::arch::wasm32::unreachable();
        #[cfg(not(target_os = "none"))]
        std::process::abort();
    }
    0
}

#[cfg(not(target_os = "none"))]
fn main() {
    std::process::exit(probe() as i32);
}
