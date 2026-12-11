//! 统计文件或标准输入的行数与字节数：`-l` 输出 `<lines>`，`-c` 输出 `<bytes>`，默认输出 `<lines> <bytes> <source>`。
#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

use apps::cmd::{
    count_lines, is_help_opt, is_safe_path, parse_opts, vfs_err_msg, ParseOptsErr, ARGC_MAX,
};
use core::fmt::Write;
use sos_app::{arg, fs, write, Stdout};
use sos_services::vfs_protocol::ERR_CAP_DENIED;

sos_app::entry!(wc);

const OPT_C: u32 = 1;
const OPT_L: u32 = 2;
const USAGE: &str = "wc: usage: wc [-l|-c] [path]\n";
static mut FILE: [u8; shared::app_fs::CAPACITY] = [0; shared::app_fs::CAPACITY];

struct ErrOut;

impl core::fmt::Write for ErrOut {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        #[cfg(all(target_arch = "riscv64", target_os = "none"))]
        {
            sos_services::console::putstr(s);
        }
        #[cfg(not(all(target_arch = "riscv64", target_os = "none")))]
        {
            write(s.as_bytes());
        }
        Ok(())
    }
}

fn wc() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let mut n = 0;
    for raw in (0..).map_while(arg) {
        let (Some(slot), Ok(text)) = (argv.get_mut(n), core::str::from_utf8(raw)) else {
            let _ = ErrOut.write_str(USAGE);
            return 1;
        };
        *slot = text;
        n += 1;
    }
    let args = &argv[..n];
    if args.len() == 1 && is_help_opt(args[0]) {
        write(concat!(
            "wc - Count lines and bytes in a file or stdin\n\n",
            "Usage: wc [-l|-c] [path]\n",
            "  -l  Print newline count only\n",
            "  -c  Print byte count only\n\n",
            "Example: ls /bin | wc -l\n",
        ).as_bytes());
        return 0;
    }
    let parsed = match parse_opts(args, b"cl") {
        Ok(opts) if opts.bits != (OPT_C | OPT_L) => opts,
        Err(ParseOptsErr::Unknown(ch)) => {
            let _ = writeln!(ErrOut, "wc: unknown option -{}", char::from(ch));
            return 1;
        }
        _ => {
            let _ = ErrOut.write_str(USAGE);
            return 1;
        }
    };
    let path = match &args[parsed.pos..] {
        [path] if !path.is_empty() => Some(*path),
        [] if sos_app::stdin_is_present() => None,
        _ => {
            let _ = ErrOut.write_str(USAGE);
            return 1;
        }
    };

    // 每个 wc 进程只执行一次；文件暂存区独占本进程的零初始化数据页。
    let file = unsafe { &mut *(&raw mut FILE) };
    let (source, lines, len) = match path {
        Some(path) => match fs::read(path.as_bytes(), file) {
            Ok(len) => (path, count_lines(&file[..len]), len),
            Err(ERR_CAP_DENIED) => {
                let cap = if is_safe_path(path) {
                    "CAP_SAFE_ACCESS"
                } else {
                    "CAP_FS_READ"
                };
                let _ = writeln!(ErrOut, "wc: {path}: permission denied ({cap})");
                return 1;
            }
            Err(err) => {
                let _ = writeln!(ErrOut, "wc: {path}: {}", vfs_err_msg(err));
                return 1;
            }
        },
        None => {
            // 流式分块统计 stdin（支持任意长度内核管道，无 16 KiB / 48 KiB 上限）。
            let chunk = &mut file[..4096];
            let mut total = 0usize;
            let mut lines = 0usize;
            loop {
                let got = sos_app::read(chunk);
                if got == 0 {
                    break;
                }
                lines += count_lines(&chunk[..got]);
                total += got;
            }
            ("<stdin>", lines, total)
        }
    };
    if parsed.bits & OPT_C != 0 {
        let _ = writeln!(Stdout, "{len}");
    } else if parsed.bits & OPT_L != 0 {
        let _ = writeln!(Stdout, "{lines}");
    } else {
        let _ = writeln!(Stdout, "{lines} {len} {source}");
    }
    0
}

#[cfg(not(target_os = "none"))]
fn main() {
    std::process::exit(wc() as i32);
}
