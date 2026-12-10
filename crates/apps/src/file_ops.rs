//! 原生分页文件与工具命令（`clear` / `touch` / `mkdir` / `write` / `cp` / `mv` / `dd` /
//! `test` / `cmp` / `blake3sum` / `ls` / `rm` / `find`）。
//! 所有大缓冲与递归每层数组均放在函数局部 `.bss`（`static mut`），避免占用 4KiB PIE 的 16KiB 栈，
//! 同时让 `--gc-sections` 仅链接当前命令用到的缓冲。

use core::mem::MaybeUninit;

use crate::cmd::{
    cmp_first_diff, is_help_opt, is_help_opt_bytes, mtime_is_newer, name_matches, parse_dd,
    parse_ls_entry, parse_opts, parse_test, resolve_path, vfs_err_name, DdErr, ParseOptsErr,
    TestErr, TestKind, ARGC_MAX, FIND_MAX_DEPTH, SHELL_PATH_MAX,
};
use crate::file_readers::{collect_args, print_vfs_err_detail, STDIN_LABEL};
use sos_app::{stdin_is_present, write};
use sos_services::{
    app_vfs::Client,
    console::{putdec, puthex_bytes, putstr},
    vfs_protocol::{ERR_CAP_DENIED, ERR_ISDIR},
};

const TREE_LIST_CAP: usize = 2048;

fn print_vfs_err(code: u32) {
    putstr(vfs_err_name(code));
    putstr(" (structured, not silent)\n");
}

fn print_vfs_write_err_detail(code: u32) {
    if code == ERR_CAP_DENIED {
        putstr("CapDenied (no CAP_FS_WRITE; D40-3 interception at vfs)\n");
    } else {
        print_vfs_err(code);
    }
}

fn write_dec_stdout(mut v: u64) {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    write(&buf[i..]);
}

/// 仅供 `cp` / `mv` / `dd` 使用的整文件暂存区（函数局部 `.bss`，未引用的命令经链接 GC 剔除）。
fn copy_file_buf() -> &'static mut [u8; shared::app_fs::CAPACITY] {
    static mut FILE: [u8; shared::app_fs::CAPACITY] = [0; shared::app_fs::CAPACITY];
    // SAFETY: 每个命令为独立单线程进程，仅在入口顺序借用一次本缓冲。
    unsafe { &mut *(&raw mut FILE) }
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
    putstr("clear -> ok\n");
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
        Ok(_) => {
            putstr("touch ");
            putstr(path);
            putstr(" -> ok\n");
            0
        }
        Err(code) => {
            putstr("touch ");
            putstr(path);
            putstr(" -> ");
            print_vfs_err(code);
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
        Ok(()) => {
            putstr("mkdir ");
            putstr(path);
            putstr(" -> ok\n");
            0
        }
        Err(code) => {
            putstr("mkdir ");
            putstr(path);
            putstr(" -> ");
            print_vfs_err(code);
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
        Ok(written) => {
            putstr("write ");
            putstr(path);
            putstr(" -> ok (");
            putdec(written);
            putstr(" bytes)\n");
            0
        }
        Err(code) => {
            putstr("write ");
            putstr(path);
            putstr(" -> ");
            print_vfs_err(code);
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
    let file = copy_file_buf();
    let mut vfs = Client::new();
    let n = match vfs.read(src.as_bytes(), file) {
        Ok(n) => n,
        Err(code) => {
            putstr("cp ");
            putstr(src);
            putstr(" ");
            putstr(dst);
            putstr(" -> ");
            print_vfs_err(code);
            return 1;
        }
    };
    match vfs.write(dst.as_bytes(), &file[..n]) {
        Ok(_) => {
            putstr("cp ");
            putstr(src);
            putstr(" ");
            putstr(dst);
            putstr(" -> ok\n");
            0
        }
        Err(code) => {
            putstr("cp ");
            putstr(src);
            putstr(" ");
            putstr(dst);
            putstr(" -> ");
            print_vfs_err(code);
            1
        }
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
    let file = copy_file_buf();
    let mut vfs = Client::new();
    let n = match vfs.read(src.as_bytes(), file) {
        Ok(n) => n,
        Err(code) => {
            putstr("mv ");
            putstr(src);
            putstr(" ");
            putstr(dst);
            putstr(" -> ");
            print_vfs_err(code);
            return 1;
        }
    };
    if let Err(code) = vfs.write(dst.as_bytes(), &file[..n]) {
        putstr("mv ");
        putstr(src);
        putstr(" ");
        putstr(dst);
        putstr(" -> ");
        print_vfs_err(code);
        return 1;
    }
    if src != dst {
        if let Err(code) = vfs.remove(src.as_bytes()) {
            putstr("mv ");
            putstr(src);
            putstr(" ");
            putstr(dst);
            putstr(" -> ");
            print_vfs_err(code);
            return 1;
        }
    }
    putstr("mv ");
    putstr(src);
    putstr(" ");
    putstr(dst);
    putstr(" -> ok\n");
    0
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
            putstr("dd: unknown operand (structured, not silent)\n");
            return 1;
        }
        Err(DdErr::Usage) => {
            putstr("dd: usage: dd if=<src> of=<dst>\n");
            return 1;
        }
    };
    let file = copy_file_buf();
    let mut vfs = Client::new();
    let n = match vfs.read(spec.iff.as_bytes(), file) {
        Ok(n) => n,
        Err(code) => {
            putstr("dd if=");
            putstr(spec.iff);
            putstr(" of=");
            putstr(spec.of);
            putstr(" -> ");
            print_vfs_err_detail(code);
            return 1;
        }
    };
    if let Err(code) = vfs.write(spec.of.as_bytes(), &file[..n]) {
        putstr("dd if=");
        putstr(spec.iff);
        putstr(" of=");
        putstr(spec.of);
        putstr(" -> ");
        print_vfs_write_err_detail(code);
        return 1;
    }
    putstr("dd if=");
    putstr(spec.iff);
    putstr(" of=");
    putstr(spec.of);
    putstr(" -> ");
    putdec(n);
    putstr(" bytes\n");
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
    let code = if ok { 0 } else { 1 };
    putstr("test");
    for arg in &argv[..argc] {
        putstr(" ");
        putstr(arg);
    }
    putstr(" -> ");
    putdec(code as usize);
    putstr("\n");
    code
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
    let mut off = 0u32;
    loop {
        let na = match vfs.read_at(a.as_bytes(), off, ba) {
            Ok(n) => n,
            Err(code) => {
                putstr("cmp ");
                putstr(a);
                putstr(" ");
                putstr(b);
                putstr(" -> ");
                print_vfs_err(code);
                return 1;
            }
        };
        let nb = match vfs.read_at(b.as_bytes(), off, bb) {
            Ok(n) => n,
            Err(code) => {
                putstr("cmp ");
                putstr(a);
                putstr(" ");
                putstr(b);
                putstr(" -> ");
                print_vfs_err(code);
                return 1;
            }
        };
        match cmp_first_diff(&ba[..na], &bb[..nb]) {
            Some(i) => {
                putstr("cmp ");
                putstr(a);
                putstr(" ");
                putstr(b);
                putstr(" -> differ at byte ");
                putdec(off as usize + i);
                putstr("\n");
                return 1;
            }
            None if na < CHUNK => {
                putstr("cmp ");
                putstr(a);
                putstr(" ");
                putstr(b);
                putstr(" -> identical\n");
                return 0;
            }
            None => match off.checked_add(na as u32) {
                Some(next) => off = next,
                None => {
                    putstr("cmp ");
                    putstr(a);
                    putstr(" ");
                    putstr(b);
                    putstr(" -> identical\n");
                    return 0;
                }
            },
        }
    }
}

pub fn blake3sum() -> u32 {
    const CHUNK: usize = 4096;
    static mut BUF: [u8; CHUNK] = [0; CHUNK];
    static mut HASHER: MaybeUninit<blake3::Hasher> = MaybeUninit::uninit();

    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("blake3sum: usage: blake3sum <path>\n");
        return 1;
    };
    if argc == 1 && is_help_opt(argv[0]) {
        putstr(
            "blake3sum - Compute the BLAKE3 cryptographic hash of a file or stdin\n\n\
Usage: blake3sum [path]\n\n\
Example: blake3sum /disk/README.TXT\n",
        );
        return 0;
    }
    let path = match &argv[..argc] {
        [path] if !path.is_empty() => Some(*path),
        [] if stdin_is_present() => None,
        _ => {
            putstr("blake3sum: usage: blake3sum <path>\n");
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
            let mut off = 0u32;
            loop {
                let n = match vfs.read_at(path.as_bytes(), off, buf) {
                    Ok(n) => n,
                    Err(code) => {
                        putstr("blake3sum ");
                        putstr(path);
                        putstr(" -> ");
                        print_vfs_err_detail(code);
                        return 1;
                    }
                };
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                let Some(next) = off.checked_add(n as u32) else {
                    break;
                };
                off = next;
                if n < CHUNK {
                    break;
                }
            }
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
    putstr("blake3sum ");
    putstr(source);
    putstr(" -> ");
    puthex_bytes(hash.as_bytes());
    putstr("\n");
    0
}

pub fn ls() -> u32 {
    const LIST_CAP: usize = 4096;
    static mut LISTING: [u8; LIST_CAP] = [0; LIST_CAP];

    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("ls: usage: ls [-l] [path]\n");
        return 1;
    };
    if argc == 1 && is_help_opt(argv[0]) {
        putstr(concat!(
            "ls - List directory entries\n\n",
            "Usage: ls [-l] [path]\n",
            "  -l  Show type, size in bytes, name, and mtime\n\n",
            "Example: ls -l /bin | wc -l\n",
        ));
        return 0;
    }
    let parsed = match parse_opts(&argv[..argc], b"l") {
        Ok(p) => p,
        Err(ParseOptsErr::Unknown(ch)) => {
            putstr("ls: unknown option -");
            if let Ok(s) = core::str::from_utf8(&[ch]) {
                putstr(s);
            }
            putstr(" (structured, not silent)\n");
            return 1;
        }
        Err(_) => {
            putstr("ls: usage: ls [-l] [path]\n");
            return 1;
        }
    };
    let path = match &argv[parsed.pos..argc] {
        [path] if !path.is_empty() => *path,
        _ => {
            putstr("ls: usage: ls [-l] [path]\n");
            return 1;
        }
    };
    let long = parsed.bits & 1 != 0;
    // SAFETY: 独立单线程进程，仅在入口借用一次。
    let listing = unsafe { &mut *(&raw mut LISTING) };
    let mut vfs = Client::new();
    let (len, count) = match vfs.list_entries(path.as_bytes(), listing) {
        Ok(v) => v,
        Err(code) => {
            putstr("ls ");
            putstr(path);
            putstr(" -> ");
            print_vfs_err(code);
            return 1;
        }
    };
    if !long {
        write(&listing[..len]);
        putstr("ls -> ");
        putdec(count);
        putstr(" entries\n");
        return 0;
    }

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
        let mut full = [0u8; SHELL_PATH_MAX];
        let fnlen = resolve_path(path.as_bytes(), name, &mut full);
        if fnlen == 0 {
            continue;
        }
        if let Ok(st) = vfs.stat(&full[..fnlen]) {
            write(if is_dir || st.kind == 2 { b"d " } else { b"f " });
            write_dec_stdout(st.size);
            write(b" ");
            write(name);
            write(b" @");
            write_dec_stdout(st.mtime);
            write(b"\n");
        }
    }
    putstr("ls -l ");
    putstr(path);
    putstr(" -> ");
    putdec(count);
    putstr(" entries\n");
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
            putstr(" (structured, not silent)\n");
            return 1;
        }
        Err(ParseOptsErr::Combined) => {
            putstr("rm: usage: rm [-r] <path> (structured, not silent)\n");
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
    putstr(if recursive { "rm -r " } else { "rm " });
    putstr(path);
    putstr(" -> ");
    match res {
        Ok(()) => {
            putstr("ok\n");
            0
        }
        Err(code) => {
            print_vfs_err(code);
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
    hits: &mut usize,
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
            write(b"find: ");
            write(child);
            write(b"\n");
            *hits += 1;
        }
        if is_dir && depth + 1 < FIND_MAX_DEPTH {
            let _ = find_walk(vfs, child, filter, depth + 1, hits);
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
                putstr("find ");
                putstr(dir);
                putstr(" -> ");
                print_vfs_err(code);
                return 1;
            }
        },
        _ => {
            putstr("find: usage: find <dir> {-name <pat>|-newer <ref>}\n");
            return 1;
        }
    };
    let mut hits = 0usize;
    match find_walk(&mut vfs, dir.as_bytes(), filter, 0, &mut hits) {
        Ok(()) => {
            putstr("find ");
            putstr(dir);
            putstr(" -> ");
            putdec(hits);
            putstr(" matches\n");
            0
        }
        Err(code) => {
            putstr("find ");
            putstr(dir);
            putstr(" -> ");
            print_vfs_err(code);
            1
        }
    }
}
