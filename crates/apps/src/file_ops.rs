//! 原生分页文件与工具命令（`clear` / `touch` / `mkdir` / `write` / `cp` / `mv` / `dd` /
//! `test` / `cmp` / `blake3sum` / `ls` / `rm` / `find`）。
//! 所有大缓冲与递归每层数组均放在函数局部 `.bss`（`static mut`），避免占用 4KiB PIE 的 16KiB 栈，
//! 同时让 `--gc-sections` 仅链接当前命令用到的缓冲。

use core::sync::atomic::{AtomicUsize, Ordering};

use crate::cmd::{
    cmp_first_diff, compute_ls_grid, hex_lower, is_help_opt, is_help_opt_bytes, is_safe_path,
    line_spans, ls_entry_color, mtime_is_newer, name_matches, parse_dd, parse_ls_entry, parse_opts,
    parse_test, resolve_path, sort_span_order, DdErr, ParseOptsErr, TestErr, TestKind, ARGC_MAX,
    FIND_MAX_DEPTH, LS_TERM_WIDTH, SHELL_PATH_MAX,
};
use crate::file_readers::{collect_args, print_vfs_cmd_err, STDIN_LABEL};
use crate::mt_logic::{
    parse_blake3_args, parse_blake3_manifest_line, Blake3ArgErr, Blake3Cmd, BLAKE3SUM_HELP,
    MT_MAX_JOBS,
};
use sos_app::{
    is_stdout_captured, stdin_is_present,
    thread::{self, JoinHandle},
    write,
};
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

const MAX_B3_ITEMS: usize = 128;

#[derive(Clone, Copy)]
struct B3WorkItem {
    path: [u8; SHELL_PATH_MAX],
    path_len: u8,
    is_stdin: bool,
    expected: [u8; 32],
    actual: [u8; 32],
    err_code: u32,
}

impl B3WorkItem {
    const EMPTY: Self = Self {
        path: [0; SHELL_PATH_MAX],
        path_len: 0,
        is_stdin: false,
        expected: [0; 32],
        actual: [0; 32],
        err_code: 0,
    };

    #[inline]
    fn path_bytes(&self) -> &[u8] {
        &self.path[..self.path_len as usize]
    }

    #[inline]
    fn path_str(&self) -> &str {
        core::str::from_utf8(self.path_bytes()).unwrap_or("")
    }
}

static mut B3_ITEMS: [B3WorkItem; MAX_B3_ITEMS] = [B3WorkItem::EMPTY; MAX_B3_ITEMS];
static B3_ITEM_COUNT: AtomicUsize = AtomicUsize::new(0);
static B3_NEXT_IDX: AtomicUsize = AtomicUsize::new(0);

fn b3_hash_stdin() -> [u8; 32] {
    let mut buf = [0u8; 4096];
    let mut hasher = blake3::Hasher::new();
    loop {
        let n = sos_app::read(&mut buf);
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    *hasher.finalize().as_bytes()
}

fn b3_hash_file(vfs: &mut Client, path: &[u8]) -> Result<[u8; 32], u32> {
    let mut buf = [0u8; 4096];
    let (fd, _) = vfs.open(path, VFS_OPEN_RDONLY)?;
    let mut hasher = blake3::Hasher::new();
    loop {
        match vfs.read_fd(fd, &mut buf) {
            Ok((0, _)) => break,
            Ok((n, _)) => {
                hasher.update(&buf[..n]);
                if n < buf.len() {
                    break;
                }
            }
            Err(code) => {
                let _ = vfs.close(fd);
                return Err(code);
            }
        }
    }
    let _ = vfs.close(fd);
    Ok(*hasher.finalize().as_bytes())
}

fn b3_worker_loop() {
    let total = B3_ITEM_COUNT.load(Ordering::Relaxed);
    let mut vfs = Client::new();
    loop {
        let idx = B3_NEXT_IDX.fetch_add(1, Ordering::Relaxed);
        if idx >= total {
            break;
        }
        // SAFETY: 每个 idx 由 fetch_add 唯一认领，各线程写入互不重叠的 `B3_ITEMS[idx]`。
        let item = unsafe { &mut (&mut *(&raw mut B3_ITEMS))[idx] };
        if item.is_stdin || item.err_code != 0 {
            continue;
        }
        match b3_hash_file(&mut vfs, item.path_bytes()) {
            Ok(digest) => item.actual = digest,
            Err(code) => item.err_code = code,
        }
    }
}

fn b3_collect_recursive(
    vfs: &mut Client,
    dir: &[u8],
    depth: usize,
    items: &mut [B3WorkItem; MAX_B3_ITEMS],
    count: &mut usize,
    had_err: &mut bool,
) {
    if depth >= FIND_MAX_DEPTH || *count >= MAX_B3_ITEMS {
        return;
    }
    let mut listing = [0u8; TREE_LIST_CAP];
    let (len, _) = match vfs.list_entries(dir, &mut listing) {
        Ok(v) => v,
        Err(code) => {
            if depth == 0 {
                if let Ok(s) = core::str::from_utf8(dir) {
                    print_vfs_cmd_err("blake3sum", s, code, false);
                }
                *had_err = true;
            }
            return;
        }
    };
    let mut spans = [(0usize, 0usize); MAX_LS_ENTRIES];
    let mut order = [0usize; MAX_LS_ENTRIES];
    let raw_n = line_spans(&listing[..len], &mut spans);
    let mut n = 0usize;
    for i in 0..raw_n {
        let (s, e) = spans[i];
        if parse_ls_entry(&listing[s..e]).is_some() {
            spans[n] = (s, e);
            n += 1;
        }
    }
    sort_span_order(&listing[..len], &spans[..n], &mut order);

    for &ord_idx in &order[..n] {
        if *count >= MAX_B3_ITEMS {
            break;
        }
        let (s, e) = spans[ord_idx];
        let Some((name, is_dir)) = parse_ls_entry(&listing[s..e]) else {
            continue;
        };
        let mut child = [0u8; SHELL_PATH_MAX];
        let cl = resolve_path(dir, name, &mut child);
        if cl == 0 {
            continue;
        }
        if is_dir {
            b3_collect_recursive(vfs, &child[..cl], depth + 1, items, count, had_err);
        } else {
            let mut item = B3WorkItem::EMPTY;
            item.path[..cl].copy_from_slice(&child[..cl]);
            item.path_len = cl as u8;
            items[*count] = item;
            *count += 1;
        }
    }
}

fn b3_load_manifest(
    vfs: &mut Client,
    source: Option<&str>,
    items: &mut [B3WorkItem; MAX_B3_ITEMS],
    count: &mut usize,
) -> Result<(), ()> {
    static mut MANIFEST_BUF: [u8; 16 * 1024] = [0; 16 * 1024];
    // SAFETY: 主线程在派生子线程前顺序读取清单。
    let mbuf = unsafe { &mut *(&raw mut MANIFEST_BUF) };
    let total = match source {
        Some(p) => match vfs.open(p.as_bytes(), VFS_OPEN_RDONLY) {
            Ok((fd, _)) => {
                let mut off = 0usize;
                while off < mbuf.len() {
                    match vfs.read_fd(fd, &mut mbuf[off..]) {
                        Ok((0, _)) => break,
                        Ok((n, _)) => off += n,
                        Err(code) => {
                            let _ = vfs.close(fd);
                            print_vfs_cmd_err("blake3sum", p, code, false);
                            return Err(());
                        }
                    }
                }
                let _ = vfs.close(fd);
                off
            }
            Err(code) => {
                print_vfs_cmd_err("blake3sum", p, code, false);
                return Err(());
            }
        },
        None => {
            let mut off = 0usize;
            while off < mbuf.len() {
                let n = sos_app::read(&mut mbuf[off..]);
                if n == 0 {
                    break;
                }
                off += n;
            }
            off
        }
    };

    let data = &mbuf[..total];
    let mut start = 0usize;
    for i in 0..=data.len() {
        if i == data.len() || data[i] == b'\n' {
            let line = &data[start..i];
            start = i + 1;
            match parse_blake3_manifest_line(line) {
                Ok(None) => {}
                Ok(Some((expected, path))) => {
                    if *count >= MAX_B3_ITEMS {
                        putstr("blake3sum: manifest exceeds 128 entries\n");
                        return Err(());
                    }
                    let mut item = B3WorkItem::EMPTY;
                    item.path[..path.len()].copy_from_slice(path);
                    item.path_len = path.len() as u8;
                    item.expected = expected;
                    items[*count] = item;
                    *count += 1;
                }
                Err(()) => {
                    putstr("blake3sum: improperly formatted BLAKE3 checksum line\n");
                    return Err(());
                }
            }
        }
    }
    Ok(())
}

pub fn blake3sum() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("blake3sum: usage: blake3sum [-r|-c] [-j N] [path...]\n");
        return 1;
    };
    let opts = match parse_blake3_args(&argv[..argc]) {
        Ok(Blake3Cmd::Help) => {
            putstr(BLAKE3SUM_HELP);
            return 0;
        }
        Ok(Blake3Cmd::Run(o)) => o,
        Err(Blake3ArgErr::UnknownOption(ch)) => {
            putstr("blake3sum: unknown option -");
            if let Ok(s) = core::str::from_utf8(&[ch]) {
                putstr(s);
            }
            putstr("\n");
            return 1;
        }
        Err(Blake3ArgErr::Usage) => {
            putstr("blake3sum: usage: blake3sum [-r|-c] [-j N] [path...]\n");
            return 1;
        }
    };

    if opts.path_count == 0 && (opts.recursive || !stdin_is_present()) {
        putstr("blake3sum: usage: blake3sum [-r|-c] [-j N] [path...]\n");
        return 1;
    }

    // 无文件参数且非 -c 清单模式：直接流式哈希标准输入（100% 兼容旧管道/重定向调用）。
    if !opts.check && (opts.path_count == 0 || (opts.path_count == 1 && opts.paths[0] == "-")) {
        if !stdin_is_present() {
            putstr("blake3sum: usage: blake3sum [-r|-c] [-j N] [path...]\n");
            return 1;
        }
        let digest = b3_hash_stdin();
        let mut hex_buf = [0u8; 64];
        if let Some(hlen) = hex_lower(&digest, &mut hex_buf) {
            write(&hex_buf[..hlen]);
            write(b"  ");
            write(STDIN_LABEL.as_bytes());
            write(b"\n");
        }
        return 0;
    }

    // SAFETY: 主线程在派生工作线程前独占构建 B3_ITEMS，并在全部 join 完成后独占读取输出。
    let items = unsafe { &mut *(&raw mut B3_ITEMS) };
    let mut count = 0usize;
    let mut had_err = false;
    let mut vfs = Client::new();

    if opts.check {
        if opts.path_count == 0 {
            if b3_load_manifest(&mut vfs, None, items, &mut count).is_err() {
                return 1;
            }
        } else {
            for &p in &opts.paths[..opts.path_count] {
                let src = if p == "-" { None } else { Some(p) };
                if b3_load_manifest(&mut vfs, src, items, &mut count).is_err() {
                    had_err = true;
                }
            }
        }
        if count == 0 {
            return if had_err { 1 } else { 0 };
        }
    } else {
        for &p in &opts.paths[..opts.path_count] {
            if count >= MAX_B3_ITEMS {
                break;
            }
            if p == "-" {
                let mut item = B3WorkItem::EMPTY;
                let lbl = STDIN_LABEL.as_bytes();
                item.path[..lbl.len()].copy_from_slice(lbl);
                item.path_len = lbl.len() as u8;
                item.is_stdin = true;
                item.actual = b3_hash_stdin();
                items[count] = item;
                count += 1;
                continue;
            }
            if opts.recursive {
                match vfs.stat(p.as_bytes()) {
                    Ok(st) if st.kind == 2 => {
                        b3_collect_recursive(
                            &mut vfs,
                            p.as_bytes(),
                            0,
                            items,
                            &mut count,
                            &mut had_err,
                        );
                    }
                    Ok(_) => {
                        if p.len() <= SHELL_PATH_MAX {
                            let mut item = B3WorkItem::EMPTY;
                            item.path[..p.len()].copy_from_slice(p.as_bytes());
                            item.path_len = p.len() as u8;
                            items[count] = item;
                            count += 1;
                        }
                    }
                    Err(code) => {
                        print_vfs_cmd_err("blake3sum", p, code, false);
                        had_err = true;
                    }
                }
            } else if p.len() <= SHELL_PATH_MAX {
                let mut item = B3WorkItem::EMPTY;
                item.path[..p.len()].copy_from_slice(p.as_bytes());
                item.path_len = p.len() as u8;
                items[count] = item;
                count += 1;
            } else {
                print_vfs_cmd_err(
                    "blake3sum",
                    p,
                    sos_services::vfs_protocol::ERR_NAMETOOLONG,
                    false,
                );
                had_err = true;
            }
        }
    }

    B3_ITEM_COUNT.store(count, Ordering::Relaxed);
    B3_NEXT_IDX.store(0, Ordering::Relaxed);

    let workers = if count <= 1 {
        1
    } else {
        opts.jobs.min(MT_MAX_JOBS).min(count)
    };

    let mut handles: [Option<JoinHandle>; MT_MAX_JOBS] = [const { None }; MT_MAX_JOBS];
    let mut spawned = 0usize;
    if workers > 1 {
        for slot in handles.iter_mut().take(workers - 1) {
            if let Ok(h) = thread::spawn_tagged(shared::ISA_TAG_RV64V, b3_worker_loop) {
                *slot = Some(h);
                spawned += 1;
            }
        }
    }
    b3_worker_loop();
    for slot in handles.iter_mut().take(spawned) {
        if let Some(h) = slot.take() {
            let _ = h.join();
        }
    }

    if opts.check {
        let mut failed = 0usize;
        for item in items.iter().take(count) {
            if item.err_code != 0 {
                print_vfs_cmd_err("blake3sum", item.path_str(), item.err_code, false);
                write(item.path_bytes());
                write(b": FAILED open or read\n");
                failed += 1;
            } else if item.actual == item.expected {
                write(item.path_bytes());
                write(b": OK\n");
            } else {
                write(item.path_bytes());
                write(b": FAILED\n");
                failed += 1;
            }
        }
        if failed > 0 {
            putstr("blake3sum: WARNING: ");
            let mut dbuf = [0u8; 20];
            if let Ok(ds) = core::str::from_utf8(format_u64_dec(failed as u64, &mut dbuf)) {
                putstr(ds);
            }
            putstr(" computed checksum(s) did NOT match\n");
            return 1;
        }
        return if had_err { 1 } else { 0 };
    }

    let mut hex_buf = [0u8; 64];
    for item in items.iter().take(count) {
        if item.err_code != 0 {
            print_vfs_cmd_err("blake3sum", item.path_str(), item.err_code, false);
            had_err = true;
            continue;
        }
        if let Some(hlen) = hex_lower(&item.actual, &mut hex_buf) {
            write(&hex_buf[..hlen]);
            write(b"  ");
            write(item.path_bytes());
            write(b"\n");
        }
    }
    if had_err {
        1
    } else {
        0
    }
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
