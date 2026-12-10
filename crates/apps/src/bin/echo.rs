//! 原样显示调用方传入的参数边界，序号从 1 开始。
#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

use apps::cmd::is_help_opt_bytes;
use core::fmt::Write;
use sos_app::{arg, Stdout};

sos_app::entry!(main);

fn main() {
    if let (Some(first), None) = (arg(0), arg(1)) {
        if is_help_opt_bytes(first) {
            sos_app::write(
                b"echo - Print arguments to standard output\n\n\
Usage: echo [text...]\n\n\
Example: echo \"hello world\"\n",
            );
            return;
        }
    }
    let args = (0..).map_while(arg);
    let _ = write!(Stdout, "echo: argc={}", args.clone().count());
    for (index, bytes) in args.enumerate() {
        let value = core::str::from_utf8(bytes).unwrap_or("<bad>");
        let _ = write!(Stdout, " argv[{}]={value}", index + 1);
    }
    sos_app::write(b"\n");
}
