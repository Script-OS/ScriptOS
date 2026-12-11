//! 标准 `echo [-n] [text...]`：将参数以单空格分隔写入标准输出，默认附带换行（`-n` 抑制尾换行）。
#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

use apps::cmd::is_help_opt_bytes;
use sos_app::{arg, write};

sos_app::entry!(main);

fn main() {
    if let (Some(first), None) = (arg(0), arg(1)) {
        if is_help_opt_bytes(first) {
            write(
                b"echo - Print arguments to standard output\n\n\
Usage: echo [-n] [text...]\n\
  -n  Do not output the trailing newline\n\n\
Example: echo \"hello world\"\n",
            );
            return;
        }
    }
    let no_newline = arg(0) == Some(b"-n".as_slice());
    let start = usize::from(no_newline);
    for (idx, bytes) in (start..).map_while(arg).enumerate() {
        if idx > 0 {
            write(b" ");
        }
        write(bytes);
    }
    if !no_newline {
        write(b"\n");
    }
}
