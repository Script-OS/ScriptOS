//! 原生分页文件命令。正文写入标准输出，摘要和诊断写入控制台。

use crate::cmd::{
    first_n_lines, is_help_opt, is_help_opt_bytes, last_n_lines, parse_head_tail_opt,
    vfs_err_name, CountKind, HeadTailErr, ARGC_MAX,
};
use sos_app::{arg, read, stdin_is_present, stdout_is_captured, write};
use sos_services::{
    app_vfs::Client,
    console::{putdec, putstr},
    vfs_protocol::{ERR_CAP_DENIED, ERR_INVALID_ARG},
};

pub(crate) const STDIN_LABEL: &str = "<stdin>";

pub(crate) fn collect_args(out: &mut [&'static str; ARGC_MAX]) -> Option<usize> {
    let mut count = 0;
    for raw in (0..).map_while(arg) {
        let slot = out.get_mut(count)?;
        *slot = core::str::from_utf8(raw).ok()?;
        count += 1;
    }
    Some(count)
}

pub(crate) fn read_stdin(out: &mut [u8]) -> usize {
    let mut total = 0;
    while total < out.len() {
        let got = read(&mut out[total..]);
        if got == 0 {
            break;
        }
        total += got;
    }
    total
}

pub(crate) fn read_source(
    client: &mut Client,
    path: Option<&str>,
    out: &mut [u8],
) -> Result<usize, u32> {
    match path {
        Some(path) => client.read(path.as_bytes(), out),
        None => Ok(read_stdin(out)),
    }
}

pub(crate) fn print_vfs_err_detail(code: u32) {
    if code == ERR_CAP_DENIED {
        putstr("CapDenied (no CAP_FS_READ; D40-3 interception at vfs)\n");
    } else {
        putstr(vfs_err_name(code));
        putstr(" (structured, not silent)\n");
    }
}

fn with_file(
    command: &str,
    source: &str,
    output: impl FnOnce(&mut Client, &mut [u8]) -> Result<usize, u32>,
) -> u32 {
    // 每个命令是独立的单线程进程，只在入口借用一次自己的零初始化数据页。
    static mut FILE: [u8; shared::app_fs::CAPACITY] = [0; shared::app_fs::CAPACITY];
    let file = unsafe { &mut *(&raw mut FILE) };
    let result = output(&mut Client::new(), file);

    putstr(command);
    putstr(" ");
    putstr(source);
    putstr(" -> ");
    match result {
        Ok(count) => {
            putdec(count);
            putstr(" bytes\n");
            0
        }
        Err(code) => {
            print_vfs_err_detail(code);
            1
        }
    }
}

pub fn cat() -> u32 {
    if let (Some(first), None) = (arg(0), arg(1)) {
        if is_help_opt_bytes(first) {
            putstr(
                "cat - Display file or standard input contents\n\n\
Usage: cat [path]\n\n\
Example: cat /disk/README.TXT\n",
            );
            return 0;
        }
    }
    let path = match arg(0) {
        Some(raw) => match core::str::from_utf8(raw) {
            Ok(path) if !path.is_empty() => Some(path),
            _ => {
                putstr("cat: usage: cat <path>\n");
                return 1;
            }
        },
        None if stdin_is_present() => None,
        None => {
            putstr("cat: usage: cat <path>\n");
            return 1;
        }
    };
    let source = path.unwrap_or(STDIN_LABEL);
    with_file("cat", source, |client, file| {
        let total = read_source(client, path, file)?;
        let preview = if stdout_is_captured() {
            total
        } else {
            total.min(1024)
        };
        write(&file[..preview]);
        putstr("\n");
        Ok(total)
    })
}

pub fn head() -> u32 {
    head_tail(false)
}

pub fn tail() -> u32 {
    head_tail(true)
}

fn head_tail(tail: bool) -> u32 {
    let command = if tail { "tail" } else { "head" };
    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        return usage(command);
    };
    if argc == 1 && is_help_opt(argv[0]) {
        if tail {
            putstr(concat!(
                "tail - Display the last lines or bytes of a file or stdin\n\n",
                "Usage: tail [-n N|-c N] [path]\n",
                "  -n N  Show last N lines (default 10)\n",
                "  -c N  Show last N bytes\n\n",
                "Example: tail -n 5 /disk/README.TXT\n",
            ));
        } else {
            putstr(concat!(
                "head - Display the first lines or bytes of a file or stdin\n\n",
                "Usage: head [-n N|-c N] [path]\n",
                "  -n N  Show first N lines (default 10)\n",
                "  -c N  Show first N bytes\n\n",
                "Example: head -n 5 /disk/README.TXT\n",
            ));
        }
        return 0;
    }
    let (kind, n_u32, path_i) = match parse_head_tail_opt(&argv[..argc]) {
        Ok(spec) => spec,
        Err(HeadTailErr::Unknown(ch)) => {
            putstr(command);
            putstr(": unknown option -");
            if let Ok(option) = core::str::from_utf8(&[ch]) {
                putstr(option);
            }
            putstr(" (structured, not silent)\n");
            return 1;
        }
        Err(_) => return usage(command),
    };
    let path = match path_i {
        Some(idx) if !argv[idx].is_empty() => Some(argv[idx]),
        None if stdin_is_present() => None,
        _ => return usage(command),
    };
    let source = path.unwrap_or(STDIN_LABEL);
    let n = n_u32 as usize;
    with_file(command, source, |client, file| {
        let bytes = match kind {
            CountKind::Lines => {
                let got = read_source(client, path, file)?;
                if tail {
                    last_n_lines(&file[..got], n)
                } else {
                    first_n_lines(&file[..got], n)
                }
            }
            CountKind::Bytes => match path {
                Some(path) => {
                    let offset = if tail {
                        let size = client.file_size(path.as_bytes())?;
                        u32::try_from(size.saturating_sub(u64::from(n_u32)))
                            .map_err(|_| ERR_INVALID_ARG)?
                    } else {
                        0
                    };
                    let got = client.read_at(path.as_bytes(), offset, &mut file[..n])?;
                    &file[..got]
                }
                None => {
                    let got = read_stdin(file);
                    if tail {
                        &file[got.saturating_sub(n)..got]
                    } else {
                        &file[..got.min(n)]
                    }
                }
            },
        };
        write(bytes);
        Ok(bytes.len())
    })
}

fn usage(command: &str) -> u32 {
    putstr(command);
    putstr(": usage: ");
    putstr(command);
    putstr(" [-n N|-c N] <path>\n");
    1
}
