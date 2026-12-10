//! Shell 将当前工作目录作为第一个实参传给系统 pwd。
#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

use apps::cmd::is_help_opt_bytes;
use sos_app::{arg, write};

sos_app::entry!(main);

fn main() {
    if let (Some(first), None) = (arg(0), arg(1)) {
        if is_help_opt_bytes(first) {
            write(
                b"pwd - Print the current working directory\n\n\
Usage: pwd\n\n\
Example: pwd\n",
            );
            return;
        }
    }
    match arg(0).and_then(|path| core::str::from_utf8(path).ok()) {
        Some(path) if !path.is_empty() => {
            write(b"pwd -> ");
            write(path.as_bytes());
            write(b"\n");
        }
        _ => write(b"pwd: cwd missing (structured, not silent)\n"),
    }
}
