//! 原生分页文件命令。正文写入标准输出，摘要和诊断写入控制台。

use crate::cmd::{
    first_n_lines, last_n_lines, parse_head_tail, vfs_err_name, CountKind, HeadTailErr, ARGC_MAX,
};
use sos_app::{arg, stdout_is_captured, write};
use sos_services::{
    app_vfs::Client,
    console::{putdec, putstr},
    vfs_protocol::{ERR_CAP_DENIED, ERR_INVALID_ARG},
};

fn with_file(
    command: &str,
    path: &str,
    output: impl FnOnce(&mut Client, &mut [u8]) -> Result<usize, u32>,
) -> u32 {
    // 每个命令是独立的单线程进程，只在入口借用一次自己的零初始化数据页。
    static mut FILE: [u8; shared::app_fs::CAPACITY] = [0; shared::app_fs::CAPACITY];
    let file = unsafe { &mut *(&raw mut FILE) };
    let result = output(&mut Client::new(), file);

    putstr(command);
    putstr(" ");
    putstr(path);
    putstr(" -> ");
    match result {
        Ok(count) => {
            putdec(count);
            putstr(" bytes\n");
            0
        }
        Err(ERR_CAP_DENIED) => {
            putstr("CapDenied (no CAP_FS_READ; D40-3 interception at vfs)\n");
            1
        }
        Err(code) => {
            putstr(vfs_err_name(code));
            putstr(" (structured, not silent)\n");
            1
        }
    }
}

pub fn cat() -> u32 {
    let Some(path) = arg(0).and_then(|s| core::str::from_utf8(s).ok()) else {
        putstr("cat: usage: cat <path>\n");
        return 1;
    };
    with_file("cat", path, |client, file| {
        let total = client.read(path.as_bytes(), file)?;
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
    let mut argc = 0;
    for raw in (0..).map_while(arg) {
        let (Some(slot), Ok(text)) = (argv.get_mut(argc), core::str::from_utf8(raw)) else {
            return usage(command);
        };
        *slot = text;
        argc += 1;
    }
    let spec = match parse_head_tail(&argv[..argc]) {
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
    let path = argv[spec.path_i];
    let n = spec.n as usize;
    with_file(command, path, |client, file| {
        let bytes = match spec.kind {
            CountKind::Lines => {
                let got = client.read(path.as_bytes(), file)?;
                if tail {
                    last_n_lines(&file[..got], n)
                } else {
                    first_n_lines(&file[..got], n)
                }
            }
            CountKind::Bytes => {
                let offset = if tail {
                    let size = client.file_size(path.as_bytes())?;
                    u32::try_from(size.saturating_sub(u64::from(spec.n)))
                        .map_err(|_| ERR_INVALID_ARG)?
                } else {
                    0
                };
                let got = client.read_at(path.as_bytes(), offset, &mut file[..n])?;
                &file[..got]
            }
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
