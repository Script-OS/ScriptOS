//! 统计文件字节数或换行符个数，默认统计换行符。
#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

use apps::cmd::{count_lines, is_help_opt, parse_opts, vfs_err_name, ParseOptsErr, ARGC_MAX};
use core::fmt::Write;
use sos_app::{arg, fs, write, Stdout};
use sos_services::vfs_protocol::ERR_CAP_DENIED;

sos_app::entry!(wc);

const OPT_C: u32 = 1;
const OPT_L: u32 = 2;
const USAGE: &[u8] = b"wc: usage: wc [-c|-l] <path>\n";
static mut FILE: [u8; shared::app_fs::CAPACITY] = [0; shared::app_fs::CAPACITY];

fn wc() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let mut n = 0;
    for raw in (0..).map_while(arg) {
        let (Some(slot), Ok(text)) = (argv.get_mut(n), core::str::from_utf8(raw)) else {
            write(USAGE);
            return 1;
        };
        *slot = text;
        n += 1;
    }
    let args = &argv[..n];
    if args.len() == 1 && is_help_opt(args[0]) {
        write(concat!(
            "wc - Count lines or bytes in a file or stdin\n\n",
            "Usage: wc [-c|-l] [path]\n",
            "  -c  Count bytes\n",
            "  -l  Count newline characters (default)\n\n",
            "Example: ls -l /bin | wc -l\n",
        ).as_bytes());
        return 0;
    }
    let parsed = match parse_opts(args, b"cl") {
        Ok(opts) if opts.bits != (OPT_C | OPT_L) => opts,
        Err(ParseOptsErr::Unknown(ch)) => {
            let _ = writeln!(Stdout, "wc: unknown option -{} (structured, not silent)", char::from(ch));
            return 1;
        }
        _ => {
            write(b"wc: usage: wc [-c|-l] <path> (structured, not silent)\n");
            return 1;
        }
    };
    let path = match &args[parsed.pos..] {
        [path] if !path.is_empty() => Some(*path),
        [] if sos_app::stdin_is_present() => None,
        _ => {
            write(USAGE);
            return 1;
        }
    };

    // 每个 wc 进程只执行一次；文件暂存区独占本进程的零初始化数据页。
    let file = unsafe { &mut *(&raw mut FILE) };
    let (source, len) = match path {
        Some(path) => match fs::read(path.as_bytes(), file) {
            Ok(len) => (path, len),
            Err(ERR_CAP_DENIED) => {
                let _ = writeln!(Stdout, "wc {path} -> CapDenied (no CAP_FS_READ; D40-3 interception at vfs)");
                return 1;
            }
            Err(err) => {
                let _ = writeln!(Stdout, "wc {path} -> {} (structured, not silent)", vfs_err_name(err));
                return 1;
            }
        },
        None => {
            let mut total = 0;
            while total < file.len() {
                let got = sos_app::read(&mut file[total..]);
                if got == 0 {
                    break;
                }
                total += got;
            }
            ("<stdin>", total)
        }
    };
    let (n, unit) = if parsed.bits & OPT_C != 0 {
        (len, "bytes")
    } else {
        (count_lines(&file[..len]), "lines")
    };
    let _ = writeln!(Stdout, "wc {source} -> {n} {unit}");
    0
}

#[cfg(not(target_os = "none"))]
fn main() {
    std::process::exit(wc() as i32);
}
