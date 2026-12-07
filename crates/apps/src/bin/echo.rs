//! 原样显示调用方传入的参数边界，序号从 1 开始。
#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

use core::fmt::Write;
use sos_app::{arg, Stdout};

sos_app::entry!(main);

fn main() {
    let args = (0..).map_while(arg);
    let _ = write!(Stdout, "echo: argc={}", args.clone().count());
    for (index, bytes) in args.enumerate() {
        let value = core::str::from_utf8(bytes).unwrap_or("<bad>");
        let _ = write!(Stdout, " argv[{}]={value}", index + 1);
    }
    sos_app::write(b"\n");
}
