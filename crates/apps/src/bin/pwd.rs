//! Shell 将当前工作目录作为第一个实参传给系统 pwd。
#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

use sos_app::{arg, write};

sos_app::entry!(main);

fn main() {
    match arg(0).and_then(|path| core::str::from_utf8(path).ok()) {
        Some(path) if !path.is_empty() => {
            write(b"pwd -> ");
            write(path.as_bytes());
            write(b"\n");
        }
        _ => write(b"pwd: cwd missing (structured, not silent)\n"),
    }
}
