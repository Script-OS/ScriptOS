//! Shell 将当前工作目录作为第一个实参传给系统 `pwd`，直接输出 `<cwd>\n`。
#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

use apps::cmd::is_help_opt_bytes;
use sos_app::{arg, write};

sos_app::entry!(pwd_main);

fn pwd_main() -> u32 {
    if let (Some(first), None) = (arg(0), arg(1)) {
        if is_help_opt_bytes(first) {
            write(
                b"pwd - Print the current working directory\n\n\
Usage: pwd\n\n\
Example: pwd\n",
            );
            return 0;
        }
    }
    match arg(0).and_then(|path| core::str::from_utf8(path).ok()) {
        Some(path) if !path.is_empty() => {
            write(path.as_bytes());
            write(b"\n");
            0
        }
        _ => {
            write(b"pwd: cwd missing\n");
            1
        }
    }
}

#[cfg(not(target_os = "none"))]
fn main() {
    std::process::exit(pwd_main() as i32);
}
