//! 原生分页文件与工具命令（`clear` / `touch` / `mkdir` / `write` / `cp` / `mv` / `dd` /
//! `test` / `cmp` / `blake3sum` / `ls` / `rm` / `find`）。
//! 所有大缓冲与递归每层数组均放在函数局部 `.bss`（`static mut`），避免占用 4KiB PIE 的 16KiB 栈，
//! 同时让 `--gc-sections` 仅链接当前命令用到的缓冲。

use core::mem::MaybeUninit;

use crate::cmd::{
    cmp_first_diff, compute_ls_grid, hex_lower, is_help_opt, is_help_opt_bytes, is_safe_path,
    line_spans, ls_entry_color, mtime_is_newer, name_matches, parse_dd, parse_ls_entry, parse_opts,
    parse_test, resolve_path, sort_span_order, DdErr, ParseOptsErr, TestErr, TestKind, ARGC_MAX,
    FIND_MAX_DEPTH, LS_TERM_WIDTH, SHELL_PATH_MAX,
};
use crate::file_readers::{collect_args, print_vfs_cmd_err, STDIN_LABEL};
use sos_app::{is_stdout_captured, stdin_is_present, write};
use sos_services::{
    app_vfs::Client,
    console::putstr,
    vfs_protocol::{
        ERR_CAP_DENIED, ERR_ISDIR, ERR_XDEV, VFS_OPEN_CREAT, VFS_OPEN_RDONLY, VFS_OPEN_TRUNC,
        VFS_OPEN_WRONLY,
    },
};

const TREE_LIST_CAP: usize = 2048;
const MAX_LS_ENTRIES: usize = 128;

fn format_u64_dec(mut v: u64, buf: &mut [u8; 20]) -> &[u8] {
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    &buf[i..]
}

fn write_dec_stdout(v: u64) {
    let mut buf = [0u8; 20];
    write(format_u64_dec(v, &mut buf));
}

fn write_spaces(n: usize) {
    const SPACES: [u8; 32] = [b' '; 32];
    let mut rem = n;
    while rem > 0 {
        let take = rem.min(SPACES.len());
        write(&SPACES[..take]);
        rem -= take;
    }
}

fn write_dec_right(v: u64, width: usize) {
    let mut buf = [0u8; 20];
    let digits = format_u64_dec(v, &mut buf);
    if width > digits.len() {
        write_spaces(width - digits.len());
    }
    write(digits);
}

fn dec_width(mut v: u64) -> usize {
    let mut w = 1usize;
    while v >= 10 {
        v /= 10;
        w += 1;
    }
    w
}

const STREAM_CHUNK: usize = 16 * 1024;

/// 供 `cp` / `mv` / `dd` 流式分块复制使用的 16 KiB 暂存区（函数局部 `.bss`，未引用命令经链接 GC 剔除）。
fn stream_chunk_buf() -> &'static mut [u8; STREAM_CHUNK] {
    static mut CHUNK: [u8; STREAM_CHUNK] = [0; STREAM_CHUNK];
    // SAFETY: 每个命令为独立单线程进程，仅在入口顺序借用一次本缓冲。
    unsafe { &mut *(&raw mut CHUNK) }
}

/// 基于有状态 VFS `OpenFile` 描述符的任意大小文件流式复制；首块预读校验通过后才创建/截断目标文件。
fn stream_copy_file(cmd: &str, vfs: &mut Client, src: &str, dst: &str) -> Result<u64, ()> {
    let chunk = stream_chunk_buf();
    let (src_fd, _) = match vfs.open(src.as_bytes(), VFS_OPEN_RDONLY) {
        Ok(v) => v,
        Err(code) => {
            print_vfs_cmd_err(cmd, src, code, false);
            return Err(());
        }
    };
    let first_n = match vfs.read_fd(src_fd, chunk) {
        Ok((n, _)) => n,
        Err(code) => {
            let _ = vfs.close(src_fd);
            print_vfs_cmd_err(cmd, src, code, false);
            return Err(());
        }
    };
    let (dst_fd, _) = match vfs.open(
        dst.as_bytes(),
        VFS_OPEN_WRONLY | VFS_OPEN_CREAT | VFS_OPEN_TRUNC,
    ) {
        Ok(v) => v,
        Err(code) => {
            let _ = vfs.close(src_fd);
            print_vfs_cmd_err(cmd, dst, code, true);
            return Err(());
        }
    };
    let mut total = 0u64;
    if first_n > 0 {
        if let Err(code) = vfs.write_all_fd(dst_fd, &chunk[..first_n]) {
            let _ = vfs.close(dst_fd);
            let _ = vfs.close(src_fd);
            print_vfs_cmd_err(cmd, dst, code, true);
            return Err(());
        }
        total += first_n as u64;
    }
    if first_n == STREAM_CHUNK && src != dst {
        loop {
            let n = match vfs.read_fd(src_fd, chunk) {
                Ok((n, _)) => n,
                Err(code) => {
                    let _ = vfs.close(dst_fd);
                    let _ = vfs.close(src_fd);
                    print_vfs_cmd_err(cmd, src, code, false);
                    return Err(());
                }
            };
            if n == 0 {
                break;
            }
            if let Err(code) = vfs.write_all_fd(dst_fd, &chunk[..n]) {
                let _ = vfs.close(dst_fd);
                let _ = vfs.close(src_fd);
                print_vfs_cmd_err(cmd, dst, code, true);
                return Err(());
            }
            total += n as u64;
            if n < STREAM_CHUNK {
                break;
            }
        }
    }
    let _ = vfs.close(dst_fd);
    let _ = vfs.close(src_fd);
    Ok(total)
}

pub fn clear() -> u32 {
    if let (Some(first), None) = (sos_app::arg(0), sos_app::arg(1)) {
        if is_help_opt_bytes(first) {
            putstr(
                "clear - Clear the terminal screen\n\n\
Usage: clear\n\n\
Example: clear\n",
            );
            return 0;
        }
    }
    putstr("\x1b[2J\x1b[H");
    0
}

pub fn touch() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("touch: usage: touch <path>\n");
        return 1;
    };
    if argc == 1 && is_help_opt(argv[0]) {
        putstr(
            "touch - Create an empty file or truncate an existing file\n\n\
Usage: touch <path>\n\n\
Example: touch /tmp/empty.txt\n",
        );
        return 0;
    }
    let path = match &argv[..argc] {
        [path] if !path.is_empty() => *path,
        _ => {
            putstr("touch: usage: touch <path>\n");
            return 1;
        }
    };
    match Client::new().write(path.as_bytes(), &[]) {
        Ok(_) => 0,
        Err(code) => {
            print_vfs_cmd_err("touch", path, code, true);
            1
        }
    }
}

pub fn mkdir() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("mkdir: usage: mkdir <path>\n");
        return 1;
    };
    if argc == 1 && is_help_opt(argv[0]) {
        putstr(
            "mkdir - Create a directory\n\n\
Usage: mkdir <path>\n\n\
Example: mkdir /tmp/work\n",
        );
        return 0;
    }
    let path = match &argv[..argc] {
        [path] if !path.is_empty() => *path,
        _ => {
            putstr("mkdir: usage: mkdir <path>\n");
            return 1;
        }
    };
    match Client::new().mkdir(path.as_bytes()) {
        Ok(()) => 0,
        Err(code) => {
            print_vfs_cmd_err("mkdir", path, code, true);
            1
        }
    }
}

pub fn write_cmd() -> u32 {
    const TEXT_MAX: usize = 1024;
    static mut BUF: [u8; TEXT_MAX] = [0; TEXT_MAX];

    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("write: usage: write <path> <text>\n");
        return 1;
    };
    if argc == 1 && is_help_opt(argv[0]) {
        putstr(
            "write - Write inline text directly to a file\n\n\
Usage: write <path> <text>\n\n\
Example: write /tmp/hello.txt \"hello world\"\n",
        );
        return 0;
    }
    if argc == 0 || argv[0].is_empty() {
        putstr("write: usage: write <path> <text>\n");
        return 1;
    }
    let path = argv[0];
    // SAFETY: 独立单线程进程，仅在入口借用一次。
    let buf = unsafe { &mut *(&raw mut BUF) };
    let mut len = 0usize;
    for (idx, part) in argv[1..argc].iter().enumerate() {
        if idx > 0 && len < TEXT_MAX {
            buf[len] = b' ';
            len += 1;
        }
        for &b in part.as_bytes() {
            if len >= TEXT_MAX {
                break;
            }
            buf[len] = b;
            len += 1;
        }
    }
    match Client::new().write(path.as_bytes(), &buf[..len]) {
        Ok(_) => 0,
        Err(code) => {
            print_vfs_cmd_err("write", path, code, true);
            1
        }
    }
}

pub fn cp() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("cp: usage: cp <src> <dst>\n");
        return 1;
    };
    if argc == 1 && is_help_opt(argv[0]) {
        putstr(
            "cp - Copy a file to another path\n\n\
Usage: cp <src> <dst>\n\n\
Example: cp /tmp/a.txt /tmp/b.txt\n",
        );
        return 0;
    }
    let (src, dst) = match &argv[..argc] {
        [src, dst] if !src.is_empty() && !dst.is_empty() => (*src, *dst),
        _ => {
            putstr("cp: usage: cp <src> <dst>\n");
            return 1;
        }
    };
    let mut vfs = Client::new();
    match stream_copy_file("cp", &mut vfs, src, dst) {
        Ok(_) => 0,
        Err(()) => 1,
    }
}

pub fn mv() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("mv: usage: mv <src> <dst>\n");
        return 1;
    };
    if argc == 1 && is_help_opt(argv[0]) {
        putstr(
            "mv - Move or rename a file\n\n\
Usage: mv <src> <dst>\n\n\
Example: mv /tmp/old.txt /tmp/new.txt\n",
        );
        return 0;
    }
    let (src, dst) = match &argv[..argc] {
        [src, dst] if !src.is_empty() && !dst.is_empty() => (*src, *dst),
        _ => {
            putstr("mv: usage: mv <src> <dst>\n");
            return 1;
        }
    };
    let mut vfs = Client::new();
    match vfs.rename(src.as_bytes(), dst.as_bytes()) {
        Ok(()) => 0,
        Err(ERR_XDEV) => {
            if stream_copy_file("mv", &mut vfs, src, dst).is_err() {
                return 1;
            }
            if src != dst {
                if let Err(code) = vfs.remove(src.as_bytes()) {
                    print_vfs_cmd_err("mv", src, code, true);
                    return 1;
                }
            }
            0
        }
        Err(code) => {
            let target = if code == ERR_CAP_DENIED && is_safe_path(dst) && !is_safe_path(src) {
                dst
            } else {
                src
            };
            print_vfs_cmd_err("mv", target, code, true);
            1
        }
    }
}

pub fn dd() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("dd: usage: dd if=<src> of=<dst>\n");
        return 1;
    };
    if argc == 1 && is_help_opt(argv[0]) {
        putstr(
            "dd - Copy raw bytes between files\n\n\
Usage: dd if=<src> of=<dst>\n\n\
Example: dd if=/tmp/in.bin of=/tmp/out.bin\n",
        );
        return 0;
    }
    let spec = match parse_dd(&argv[..argc]) {
        Ok(spec) => spec,
        Err(DdErr::Unknown) => {
            putstr("dd: unknown operand\n");
            return 1;
        }
        Err(DdErr::Usage) => {
            putstr("dd: usage: dd if=<src> of=<dst>\n");
            return 1;
        }
    };
    let mut vfs = Client::new();
    let Ok(n) = stream_copy_file("dd", &mut vfs, spec.iff, spec.of) else {
        return 1;
    };
    write_dec_stdout(n);
    write(b" bytes copied\n");
    0
}

pub fn test_cmd() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("test: usage: test -f|-d|-z|-n <x> | test <a> =|!= <b>\n");
        return 1;
    };
    if argc == 1 && is_help_opt(argv[0]) {
        putstr(concat!(
            "test - Evaluate file or string conditions (exit 0 if true, 1 if false)\n\n",
            "Usage: test -f|-d|-z|-n <x> | test <a> =|!= <b>\n",
            "  -f/-d  True if path is a file / directory\n",
            "  -z/-n  True if string is empty / non-empty\n\n",
            "Example: test -z \"\" && echo empty\n",
        ));
        return 0;
    }
    let spec = match parse_test(&argv[..argc]) {
        Ok(spec) => spec,
        Err(TestErr::Usage) => {
            putstr("test: usage: test -f|-d|-z|-n <x> | test <a> =|!= <b>\n");
            return 1;
        }
    };
    let ok = match spec.kind {
        TestKind::File => Client::new()
            .stat(argv[spec.a].as_bytes())
            .is_ok_and(|st| st.kind == 1),
        TestKind::Dir => Client::new()
            .stat(argv[spec.a].as_bytes())
            .is_ok_and(|st| st.kind == 2),
        TestKind::Empty => argv[spec.a].is_empty(),
        TestKind::Nonempty => !argv[spec.a].is_empty(),
        TestKind::Eq => argv[spec.a] == argv[spec.b],
        TestKind::Ne => argv[spec.a] != argv[spec.b],
    };
    if ok {
        0
    } else {
        1
    }
}

pub fn cmp() -> u32 {
    const CHUNK: usize = 4096;
    static mut BA: [u8; CHUNK] = [0; CHUNK];
    static mut BB: [u8; CHUNK] = [0; CHUNK];

    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("cmp: usage: cmp <a> <b>\n");
        return 1;
    };
    if argc == 1 && is_help_opt(argv[0]) {
        putstr(
            "cmp - Compare two files byte-by-byte\n\n\
Usage: cmp <file-a> <file-b>\n\n\
Example: cmp /tmp/a /tmp/b\n",
        );
        return 0;
    }
    let (a, b) = match &argv[..argc] {
        [a, b] if !a.is_empty() && !b.is_empty() => (*a, *b),
        _ => {
            putstr("cmp: usage: cmp <a> <b>\n");
            return 1;
        }
    };
    // SAFETY: 独立单线程进程，仅在入口借用一次。
    let ba = unsafe { &mut *(&raw mut BA) };
    let bb = unsafe { &mut *(&raw mut BB) };
    let mut vfs = Client::new();
    let (fda, _) = match vfs.open(a.as_bytes(), VFS_OPEN_RDONLY) {
        Ok(v) => v,
        Err(code) => {
            print_vfs_cmd_err("cmp", a, code, false);
            return 1;
        }
    };
    let (fdb, _) = match vfs.open(b.as_bytes(), VFS_OPEN_RDONLY) {
        Ok(v) => v,
        Err(code) => {
            let _ = vfs.close(fda);
            print_vfs_cmd_err("cmp", b, code, false);
            return 1;
        }
    };
    let mut off = 0u64;
    let rc = loop {
        let na = match vfs.read_fd(fda, ba) {
            Ok((n, _)) => n,
            Err(code) => {
                print_vfs_cmd_err("cmp", a, code, false);
                break 1;
            }
        };
        let nb = match vfs.read_fd(fdb, bb) {
            Ok((n, _)) => n,
            Err(code) => {
                print_vfs_cmd_err("cmp", b, code, false);
                break 1;
            }
        };
        match cmp_first_diff(&ba[..na], &bb[..nb]) {
            Some(i) => {
                write(b"cmp: ");
                write(a.as_bytes());
                write(b" ");
                write(b.as_bytes());
                write(b" differ: byte ");
                write_dec_stdout(off + i as u64);
                write(b"\n");
                break 1;
            }
            None if na < CHUNK => break 0,
            None => off = off.saturating_add(na as u64),
        }
    };
    let _ = vfs.close(fdb);
    let _ = vfs.close(fda);
    rc
}

pub fn blake3sum() -> u32 {
    const CHUNK: usize = 4096;
    static mut BUF: [u8; CHUNK] = [0; CHUNK];
    static mut HASHER: MaybeUninit<blake3::Hasher> = MaybeUninit::uninit();

    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("blake3sum: usage: blake3sum [path]\n");
        return 1;
    };
    if argc == 1 && is_help_opt(argv[0]) {
        putstr(
            "blake3sum - Compute the BLAKE3 cryptographic hash of a file or stdin\n\n\
Usage: blake3sum [path]\n\n\
Example: blake3sum /mnt/disk/README.TXT\n",
        );
        return 0;
    }
    let path = match &argv[..argc] {
        [path] if !path.is_empty() => Some(*path),
        [] if stdin_is_present() => None,
        _ => {
            putstr("blake3sum: usage: blake3sum [path]\n");
            return 1;
        }
    };
    let source = path.unwrap_or(STDIN_LABEL);
    // SAFETY: 独立单线程进程，仅在入口初始化并借用一次。
    let buf = unsafe { &mut *(&raw mut BUF) };
    let hasher = unsafe { (&mut *(&raw mut HASHER)).write(blake3::Hasher::new()) };

    match path {
        Some(path) => {
            let mut vfs = Client::new();
            let (fd, _) = match vfs.open(path.as_bytes(), VFS_OPEN_RDONLY) {
                Ok(v) => v,
                Err(code) => {
                    print_vfs_cmd_err("blake3sum", path, code, false);
                    return 1;
                }
            };
            loop {
                let n = match vfs.read_fd(fd, buf) {
                    Ok((n, _)) => n,
                    Err(code) => {
                        let _ = vfs.close(fd);
                        print_vfs_cmd_err("blake3sum", path, code, false);
                        return 1;
                    }
                };
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                if n < CHUNK {
                    break;
                }
            }
            let _ = vfs.close(fd);
        }
        None => loop {
            let n = sos_app::read(buf);
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        },
    }

    let hash = hasher.finalize();
    let mut hex_buf = [0u8; 64];
    if let Some(hlen) = hex_lower(hash.as_bytes(), &mut hex_buf) {
        write(&hex_buf[..hlen]);
        write(b"  ");
        write(source.as_bytes());
        write(b"\n");
    }
    0
}

fn write_ls_name(dir_path: &str, entry: &[u8], is_dir: bool, colorize: bool) {
    if colorize {
        if let Some(ansi) = ls_entry_color(dir_path, entry, is_dir) {
            write(ansi);
            write(entry);
            write(b"\x1b[0m");
            return;
        }
    }
    write(entry);
}

pub fn ls() -> u32 {
    const LIST_CAP: usize = 4096;
    static mut LISTING: [u8; LIST_CAP] = [0; LIST_CAP];
    static mut SPANS: [(usize, usize); MAX_LS_ENTRIES] = [(0, 0); MAX_LS_ENTRIES];
    static mut ORDER: [usize; MAX_LS_ENTRIES] = [0; MAX_LS_ENTRIES];
    static mut LONG_META: [(bool, u8, u64, u64); MAX_LS_ENTRIES] = [(false, 0, 0, 0); MAX_LS_ENTRIES];

    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("ls: usage: ls [-l|-1] [path]\n");
        return 1;
    };
    if argc == 1 && is_help_opt(argv[0]) {
        putstr(concat!(
            "ls - List directory entries\n\n",
            "Usage: ls [-l|-1] [path]\n",
            "  -l  Show aligned long format (type, size, mtime, name)\n",
            "  -1  List one plain entry per line (no colors)\n\n",
            "Example: ls -l /bin | wc -l\n",
        ));
        return 0;
    }
    let parsed = match parse_opts(&argv[..argc], b"l1") {
        Ok(p) => p,
        Err(ParseOptsErr::Unknown(ch)) => {
            putstr("ls: unknown option -");
            if let Ok(s) = core::str::from_utf8(&[ch]) {
                putstr(s);
            }
            putstr("\n");
            return 1;
        }
        Err(_) => {
            putstr("ls: usage: ls [-l|-1] [path]\n");
            return 1;
        }
    };
    let path = match &argv[parsed.pos..argc] {
        [path] if !path.is_empty() => *path,
        _ => {
            putstr("ls: usage: ls [-l|-1] [path]\n");
            return 1;
        }
    };
    let long = parsed.bits & 1 != 0;
    let one_per_line = parsed.bits & 2 != 0;
    // SAFETY: 独立单线程进程，仅在入口借用一次。
    let listing = unsafe { &mut *(&raw mut LISTING) };
    let mut vfs = Client::new();
    let (len, _) = match vfs.list_entries(path.as_bytes(), listing) {
        Ok(v) => v,
        Err(code) => {
            print_vfs_cmd_err("ls", path, code, false);
            return 1;
        }
    };
    let data = &listing[..len];
    let spans = unsafe { &mut *(&raw mut SPANS) };
    let order = unsafe { &mut *(&raw mut ORDER) };
    let raw_n = line_spans(data, spans);
    // Filter out empty lines while keeping valid spans.
    let mut n = 0usize;
    for i in 0..raw_n {
        let (s, e) = spans[i];
        if parse_ls_entry(&data[s..e]).is_some() {
            spans[n] = (s, e);
            n += 1;
        }
    }
    if n == 0 {
        return 0;
    }
    sort_span_order(data, &spans[..n], order);
    let captured = is_stdout_captured();

    if long {
        let meta = unsafe { &mut *(&raw mut LONG_META) };
        let mut max_size_w = 1usize;
        let mut max_mtime_w = 1usize;
        for slot in 0..n {
            let (s, e) = spans[order[slot]];
            let line = &data[s..e];
            let Some((name, is_dir)) = parse_ls_entry(line) else {
                meta[slot] = (false, 0, 0, 0);
                continue;
            };
            let mut full = [0u8; SHELL_PATH_MAX];
            let fnlen = resolve_path(path.as_bytes(), name, &mut full);
            if fnlen == 0 {
                meta[slot] = (false, 0, 0, 0);
                continue;
            }
            if let Ok(st) = vfs.stat(&full[..fnlen]) {
                let kind = if is_dir || st.kind == 2 { 2 } else { 1 };
                max_size_w = max_size_w.max(dec_width(st.size));
                max_mtime_w = max_mtime_w.max(dec_width(st.mtime));
                meta[slot] = (true, kind, st.size, st.mtime);
            } else {
                meta[slot] = (false, 0, 0, 0);
            }
        }
        for slot in 0..n {
            let (valid, kind, size, mtime) = meta[slot];
            if !valid {
                continue;
            }
            let (s, e) = spans[order[slot]];
            let entry = &data[s..e];
            let is_dir = kind == 2 || entry.ends_with(b"/");
            write(if is_dir { b"d " } else { b"f " });
            write_dec_right(size, max_size_w);
            write(b"  @");
            write_dec_right(mtime, max_mtime_w);
            write(b"  ");
            write_ls_name(path, entry, is_dir, !captured);
            write(b"\n");
        }
        return 0;
    }

    if one_per_line || captured {
        for &idx in &order[..n] {
            let (s, e) = spans[idx];
            write(&data[s..e]);
            write(b"\n");
        }
        return 0;
    }

    // Default interactive multi-column colored layout (80 columns).
    let mut max_entry_len = 0usize;
    for &idx in &order[..n] {
        let (s, e) = spans[idx];
        max_entry_len = max_entry_len.max(e - s);
    }
    let grid = compute_ls_grid(n, max_entry_len, LS_TERM_WIDTH);
    for row in 0..grid.rows {
        for col in 0..grid.cols {
            let pos = col * grid.rows + row;
            if pos >= n {
                break;
            }
            let (s, e) = spans[order[pos]];
            let entry = &data[s..e];
            let is_dir = entry.ends_with(b"/");
            write_ls_name(path, entry, is_dir, true);
            if (col + 1) * grid.rows + row < n {
                write_spaces(grid.col_width.saturating_sub(entry.len()));
            }
        }
        write(b"\n");
    }
    0
}

fn rm_tree(vfs: &mut Client, path: &[u8], depth: usize) -> Result<(), u32> {
    static mut LISTINGS: [[u8; TREE_LIST_CAP]; FIND_MAX_DEPTH] =
        [[0; TREE_LIST_CAP]; FIND_MAX_DEPTH];
    static mut PATHS: [[u8; SHELL_PATH_MAX]; FIND_MAX_DEPTH] =
        [[0; SHELL_PATH_MAX]; FIND_MAX_DEPTH];

    match vfs.remove(path) {
        Ok(()) => return Ok(()),
        Err(ERR_ISDIR) => {}
        Err(code) => return Err(code),
    }
    if depth >= FIND_MAX_DEPTH {
        return Err(ERR_ISDIR);
    }
    // SAFETY: 单线程递归，每层 depth 严格递增且 < FIND_MAX_DEPTH，各层仅访问自身槽。
    let listing_ptr = unsafe { (&raw mut LISTINGS).cast::<[u8; TREE_LIST_CAP]>().add(depth) };
    let (len, _) = vfs.list_entries(path, unsafe { &mut *listing_ptr })?;
    let listing = unsafe { core::slice::from_raw_parts(listing_ptr.cast::<u8>(), len) };

    let child_ptr = unsafe { (&raw mut PATHS).cast::<[u8; SHELL_PATH_MAX]>().add(depth) };
    let mut i = 0;
    while i < len {
        let start = i;
        while i < len && listing[i] != b'\n' {
            i += 1;
        }
        let line = &listing[start..i];
        if i < len {
            i += 1;
        }
        let Some((name, _)) = parse_ls_entry(line) else {
            continue;
        };
        let cl = resolve_path(path, name, unsafe { &mut *child_ptr });
        if cl == 0 {
            continue;
        }
        let child = unsafe { core::slice::from_raw_parts(child_ptr.cast::<u8>(), cl) };
        rm_tree(vfs, child, depth + 1)?;
    }
    vfs.remove(path)
}

pub fn rm() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("rm: usage: rm [-r] <path>\n");
        return 1;
    };
    if argc == 1 && is_help_opt(argv[0]) {
        putstr(concat!(
            "rm - Remove files or directories\n\n",
            "Usage: rm [-r] <path>\n",
            "  -r  Remove directories and their contents recursively\n\n",
            "Example: rm -r /tmp/old\n",
        ));
        return 0;
    }
    let parsed = match parse_opts(&argv[..argc], b"r") {
        Ok(p) => p,
        Err(ParseOptsErr::Unknown(ch)) => {
            putstr("rm: unknown option -");
            if let Ok(s) = core::str::from_utf8(&[ch]) {
                putstr(s);
            }
            putstr("\n");
            return 1;
        }
        Err(ParseOptsErr::Combined) => {
            putstr("rm: usage: rm [-r] <path>\n");
            return 1;
        }
    };
    let path = match &argv[parsed.pos..argc] {
        [path] if !path.is_empty() => *path,
        _ => {
            putstr("rm: usage: rm [-r] <path>\n");
            return 1;
        }
    };
    let recursive = parsed.bits & 1 != 0;
    let mut vfs = Client::new();
    let res = if recursive {
        rm_tree(&mut vfs, path.as_bytes(), 0)
    } else {
        vfs.remove(path.as_bytes())
    };
    match res {
        Ok(()) => 0,
        Err(code) => {
            print_vfs_cmd_err("rm", path, code, true);
            1
        }
    }
}

#[derive(Clone, Copy)]
enum FindFilter<'a> {
    Name(&'a [u8]),
    Newer(u64),
}

fn find_walk(
    vfs: &mut Client,
    dir: &[u8],
    filter: FindFilter<'_>,
    depth: usize,
) -> Result<(), u32> {
    static mut LISTINGS: [[u8; TREE_LIST_CAP]; FIND_MAX_DEPTH] =
        [[0; TREE_LIST_CAP]; FIND_MAX_DEPTH];
    static mut PATHS: [[u8; SHELL_PATH_MAX]; FIND_MAX_DEPTH] =
        [[0; SHELL_PATH_MAX]; FIND_MAX_DEPTH];

    if depth >= FIND_MAX_DEPTH {
        return Ok(());
    }
    // SAFETY: 单线程递归，每层 depth 严格递增且 < FIND_MAX_DEPTH，各层仅访问自身槽。
    let listing_ptr = unsafe { (&raw mut LISTINGS).cast::<[u8; TREE_LIST_CAP]>().add(depth) };
    let (len, _) = match vfs.list_entries(dir, unsafe { &mut *listing_ptr }) {
        Ok(v) => v,
        Err(code) if depth == 0 => return Err(code),
        Err(_) => return Ok(()),
    };
    let listing = unsafe { core::slice::from_raw_parts(listing_ptr.cast::<u8>(), len) };

    let child_ptr = unsafe { (&raw mut PATHS).cast::<[u8; SHELL_PATH_MAX]>().add(depth) };
    let mut i = 0;
    while i < len {
        let start = i;
        while i < len && listing[i] != b'\n' {
            i += 1;
        }
        let line = &listing[start..i];
        if i < len {
            i += 1;
        }
        let Some((name, is_dir)) = parse_ls_entry(line) else {
            continue;
        };
        let cl = resolve_path(dir, name, unsafe { &mut *child_ptr });
        if cl == 0 {
            continue;
        }
        let child = unsafe { core::slice::from_raw_parts(child_ptr.cast::<u8>(), cl) };
        let keep = match filter {
            FindFilter::Name(pat) => name_matches(name, pat),
            FindFilter::Newer(refer) => vfs
                .stat(child)
                .is_ok_and(|st| mtime_is_newer(st.mtime, refer)),
        };
        if keep {
            write(child);
            write(b"\n");
        }
        if is_dir && depth + 1 < FIND_MAX_DEPTH {
            let _ = find_walk(vfs, child, filter, depth + 1);
        }
    }
    Ok(())
}

pub fn find() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("find: usage: find <dir> {-name <pat>|-newer <ref>}\n");
        return 1;
    };
    if argc == 1 && is_help_opt(argv[0]) {
        putstr(concat!(
            "find - Search directory trees by name substring or mtime\n\n",
            "Usage: find <dir> {-name <pat> | -newer <ref>}\n",
            "  -name <pat>   Match entries containing substring <pat>\n",
            "  -newer <ref>  Match entries newer than <ref>\n\n",
            "Example: find /tmp -name .txt\n",
        ));
        return 0;
    }
    let (dir, pred, val) = match &argv[..argc] {
        [dir, pred, val] if !dir.is_empty() => (*dir, *pred, *val),
        _ => {
            putstr("find: usage: find <dir> {-name <pat>|-newer <ref>}\n");
            return 1;
        }
    };
    let mut vfs = Client::new();
    let filter = match pred {
        "-name" => FindFilter::Name(val.as_bytes()),
        "-newer" => match vfs.stat(val.as_bytes()) {
            Ok(st) => FindFilter::Newer(st.mtime),
            Err(code) => {
                print_vfs_cmd_err("find", val, code, false);
                return 1;
            }
        },
        _ => {
            putstr("find: usage: find <dir> {-name <pat>|-newer <ref>}\n");
            return 1;
        }
    };
    match find_walk(&mut vfs, dir.as_bytes(), filter, 0) {
        Ok(()) => 0,
        Err(code) => {
            print_vfs_cmd_err("find", dir, code, false);
            1
        }
    }
}
