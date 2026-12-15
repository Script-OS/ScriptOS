//! 原生分页文件命令（`cat` / `head` / `tail`）。正文写入标准输出，错误写入控制台。

use crate::cmd::{
    first_n_lines, is_help_opt, is_help_opt_bytes, is_safe_path, last_n_lines, pager_line_count,
    pager_line_slice, parse_head_tail_opt, vfs_err_msg, CountKind, HeadTailErr, ARGC_MAX,
    MORE_HELP,
};
use shared::Error;
use sos_app::{arg, is_stdout_captured, read, stdin_is_present, write};
use sos_services::{
    app_vfs::Client,
    console::{putdec, putstr},
    syscall,
    vfs_protocol::{ERR_CAP_DENIED, ERR_INVALID_ARG, VFS_OPEN_RDONLY},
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

/// 标准 CLI VFS 错误输出：`<cmd>: <target>: <reason>\n`（走控制台，不污染 stdout 捕获）。
pub(crate) fn print_vfs_cmd_err(command: &str, target: &str, code: u32, is_write: bool) {
    putstr(command);
    putstr(": ");
    putstr(target);
    putstr(": ");
    if code == ERR_CAP_DENIED {
        putstr("permission denied (");
        if is_safe_path(target) {
            putstr("CAP_SAFE_ACCESS");
        } else if is_write {
            putstr("CAP_FS_WRITE");
        } else {
            putstr("CAP_FS_READ");
        }
        putstr(")\n");
    } else {
        putstr(vfs_err_msg(code));
        putstr("\n");
    }
}

fn with_file(
    command: &str,
    source: &str,
    output: impl FnOnce(&mut Client, &mut [u8]) -> Result<(), u32>,
) -> u32 {
    // 每个命令是独立的单线程进程，只在入口借用一次自己的零初始化数据页。
    static mut FILE: [u8; shared::app_fs::CAPACITY] = [0; shared::app_fs::CAPACITY];
    let file = unsafe { &mut *(&raw mut FILE) };
    match output(&mut Client::new(), file) {
        Ok(()) => 0,
        Err(code) => {
            print_vfs_cmd_err(command, source, code, false);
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
Example: cat /mnt/disk/README.TXT\n",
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
    const CAT_CHUNK: usize = 16 * 1024;
    static mut CAT_BUF: [u8; CAT_CHUNK] = [0; CAT_CHUNK];
    // SAFETY: 独立单线程进程，仅在入口借用一次局部 .bss 缓冲。
    let chunk = unsafe { &mut *(&raw mut CAT_BUF) };
    let captured = is_stdout_captured();

    let Some(file_path) = path else {
        let stdin_chunk = &mut chunk[..4096];
        let mut printed = 0usize;
        let mut last_byte = b'\n';
        loop {
            let got = read(stdin_chunk);
            if got == 0 {
                break;
            }
            if captured {
                write(&stdin_chunk[..got]);
                if sos_app::is_stdout_broken_pipe() {
                    break;
                }
            } else if printed < 1024 {
                let take = got.min(1024 - printed);
                write(&stdin_chunk[..take]);
                last_byte = stdin_chunk[take - 1];
                printed += take;
            }
        }
        if !captured && printed > 0 && last_byte != b'\n' {
            write(b"\n");
        }
        return 0;
    };

    let mut client = Client::new();
    let (fd, _) = match client.open(file_path.as_bytes(), VFS_OPEN_RDONLY) {
        Ok(v) => v,
        Err(code) => {
            print_vfs_cmd_err("cat", file_path, code, false);
            return 1;
        }
    };
    let mut printed = 0usize;
    let mut last_byte = b'\n';
    loop {
        let got = match client.read_fd(fd, chunk) {
            Ok((n, _)) => n,
            Err(code) => {
                let _ = client.close(fd);
                print_vfs_cmd_err("cat", file_path, code, false);
                return 1;
            }
        };
        if got == 0 {
            break;
        }
        if captured {
            write(&chunk[..got]);
            if sos_app::is_stdout_broken_pipe() {
                break;
            }
        } else {
            let take = got.min(1024 - printed);
            if take > 0 {
                write(&chunk[..take]);
                last_byte = chunk[take - 1];
                printed += take;
            }
            if printed >= 1024 {
                break;
            }
        }
        if got < CAT_CHUNK {
            break;
        }
    }
    let _ = client.close(fd);
    if !captured && printed > 0 && last_byte != b'\n' {
        write(b"\n");
    }
    0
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
                "Example: tail -n 5 /mnt/disk/README.TXT\n",
            ));
        } else {
            putstr(concat!(
                "head - Display the first lines or bytes of a file or stdin\n\n",
                "Usage: head [-n N|-c N] [path]\n",
                "  -n N  Show first N lines (default 10)\n",
                "  -c N  Show first N bytes\n\n",
                "Example: head -n 5 /mnt/disk/README.TXT\n",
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
            putstr("\n");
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
        // `head` 从 stdin 流式读取：达到 N 行或 N 字节后立即退出，自动关闭读端并向并发上游触发 BrokenPipe 背压！
        if !tail && path.is_none() {
            let chunk = &mut file[..4096];
            let mut rem = n;
            let mut last_byte = b'\n';
            let mut emitted = false;
            while rem > 0 {
                let want = match kind {
                    CountKind::Bytes => rem.min(chunk.len()),
                    CountKind::Lines => chunk.len(),
                };
                let got = read(&mut chunk[..want]);
                if got == 0 {
                    break;
                }
                match kind {
                    CountKind::Bytes => {
                        write(&chunk[..got]);
                        last_byte = chunk[got - 1];
                        emitted = true;
                        rem -= got;
                    }
                    CountKind::Lines => {
                        let mut take = got;
                        for (i, &b) in chunk[..got].iter().enumerate() {
                            if b == b'\n' {
                                rem -= 1;
                                if rem == 0 {
                                    take = i + 1;
                                    break;
                                }
                            }
                        }
                        if take > 0 {
                            write(&chunk[..take]);
                            last_byte = chunk[take - 1];
                            emitted = true;
                        }
                    }
                }
                if sos_app::is_stdout_broken_pipe() {
                    break;
                }
            }
            if !is_stdout_captured() && emitted && last_byte != b'\n' {
                write(b"\n");
            }
            return Ok(());
        }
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
        if !is_stdout_captured() && !bytes.is_empty() && bytes[bytes.len() - 1] != b'\n' {
            write(b"\n");
        }
        Ok(())
    })
}

fn usage(command: &str) -> u32 {
    putstr(command);
    putstr(": usage: ");
    putstr(command);
    putstr(" [-n N|-c N] <path>\n");
    1
}

const MORE_PAGE_LINES: usize = 23;
const MORE_POLL_YIELD_TICKS: u64 = 40_000;

fn emit_page_range(data: &[u8], start_line: usize, end_line: usize) {
    let (s, e) = pager_line_slice(data, start_line, end_line);
    if s >= e {
        return;
    }
    let slice = &data[s..e];
    write(slice);
    if slice[slice.len() - 1] != b'\n' {
        write(b"\n");
    }
}

pub fn more() -> u32 {
    if arg(1).is_some() {
        putstr("more: usage: more [path]\n");
        return 1;
    }
    if let Some(first) = arg(0) {
        if is_help_opt_bytes(first) {
            putstr(MORE_HELP);
            return 0;
        }
    }
    let path = match arg(0) {
        Some(raw) => match core::str::from_utf8(raw) {
            Ok(p) if !p.is_empty() => Some(p),
            _ => {
                putstr("more: usage: more [path]\n");
                return 1;
            }
        },
        None if stdin_is_present() => None,
        None => {
            putstr("more: usage: more [path]\n");
            return 1;
        }
    };
    let source = path.unwrap_or(STDIN_LABEL);
    with_file("more", source, |client, file| {
        let total = read_source(client, path, file)?;
        let data = &file[..total];
        if is_stdout_captured() {
            write(data);
            return Ok(());
        }
        let total_lines = pager_line_count(data);
        if total_lines == 0 {
            return Ok(());
        }
        if total_lines <= MORE_PAGE_LINES {
            write(data);
            if data[data.len() - 1] != b'\n' {
                write(b"\n");
            }
            return Ok(());
        }

        let mut top = 0usize;
        let mut shown_end = MORE_PAGE_LINES.min(total_lines);
        emit_page_range(data, 0, shown_end);

        while shown_end < total_lines {
            let pct = ((shown_end * 100) / total_lines).min(100);
            putstr("\x1b[7m--More--(");
            putdec(pct);
            putstr("%) [Space:page Enter:line b:back q:quit]--\x1b[0m");

            loop {
                let (err, ch) = syscall::getchar();
                if err != Error::Success {
                    syscall::yield_wait(MORE_POLL_YIELD_TICKS);
                    continue;
                }
                match ch {
                    b' ' => {
                        putstr("\r\x1b[2K");
                        let next_end = (shown_end + MORE_PAGE_LINES).min(total_lines);
                        emit_page_range(data, shown_end, next_end);
                        top = shown_end;
                        shown_end = next_end;
                        break;
                    }
                    b'\r' | b'\n' => {
                        putstr("\r\x1b[2K");
                        let next_end = (shown_end + 1).min(total_lines);
                        emit_page_range(data, shown_end, next_end);
                        shown_end = next_end;
                        top = shown_end.saturating_sub(MORE_PAGE_LINES);
                        break;
                    }
                    b'b' | b'B' => {
                        putstr("\r\x1b[2K\x1b[2J\x1b[H");
                        top = top.saturating_sub(MORE_PAGE_LINES);
                        shown_end = (top + MORE_PAGE_LINES).min(total_lines);
                        emit_page_range(data, top, shown_end);
                        break;
                    }
                    b'q' | b'Q' | 0x03 => {
                        putstr("\r\x1b[2K");
                        return Ok(());
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    })
}
