//! 原生分页文本过滤命令（`grep` / `sort` / `uniq` / `cut` / `tr`）。
//! 正文写入标准输出（支持管道与重定向捕获），摘要与诊断写入控制台。
//! 所有大缓冲均放在 `.bss`（`static mut`），避免占用 4KiB PIE 的 16KiB 栈。

use crate::cmd::{
    cut_field, is_help_opt, line_spans, name_matches, parse_pid, sort_span_order, tr_apply,
    uniq_adjacent, ARGC_MAX,
};
use crate::file_readers::{
    collect_args, print_vfs_err_detail, read_source, STDIN_LABEL,
};
use sos_app::{stdin_is_present, write};
use sos_services::{
    app_vfs::Client,
    console::{putdec, putstr},
};

const MAX_LINES: usize = 256;

fn print_err(command: &str, source: &str, code: u32) {
    putstr(command);
    putstr(" ");
    putstr(source);
    putstr(" -> ");
    print_vfs_err_detail(code);
}

fn load_input(path: Option<&str>) -> Result<&'static [u8], u32> {
    // 每个命令是独立单线程进程，只在入口借用一次本进程的零初始化 `.bss` 缓冲区。
    static mut FILE: [u8; shared::app_fs::CAPACITY] = [0; shared::app_fs::CAPACITY];
    let file = unsafe { &mut *(&raw mut FILE) };
    let total = read_source(&mut Client::new(), path, file)?;
    Ok(&file[..total])
}

pub fn grep() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("grep: usage: grep <pat> <file>\n");
        return 1;
    };
    if argc == 1 && is_help_opt(argv[0]) {
        putstr(
            "grep - Search lines matching a literal substring\n\n\
Usage: grep <pattern> [file]\n\n\
Example: grep \"hello world\" /tmp/note.txt\n",
        );
        return 0;
    }
    let (pat, path) = match &argv[..argc] {
        [pat, path] if !pat.is_empty() && !path.is_empty() => (*pat, Some(*path)),
        [pat] if !pat.is_empty() && stdin_is_present() => (*pat, None),
        _ => {
            putstr("grep: usage: grep <pat> <file>\n");
            return 1;
        }
    };
    let source = path.unwrap_or(STDIN_LABEL);
    let data = match load_input(path) {
        Ok(data) => data,
        Err(err) => {
            putstr("grep ");
            putstr(pat);
            putstr(" ");
            putstr(source);
            putstr(" -> ");
            print_vfs_err_detail(err);
            return 1;
        }
    };

    let pb = pat.as_bytes();
    let mut hits = 0usize;
    let mut start = 0usize;
    for (i, &b) in data.iter().enumerate() {
        if b == b'\n' {
            let line = &data[start..i];
            if name_matches(line, pb) {
                hits += 1;
                write(line);
                write(b"\n");
            }
            start = i + 1;
        }
    }
    if start < data.len() {
        let line = &data[start..];
        if name_matches(line, pb) {
            hits += 1;
            write(line);
            write(b"\n");
        }
    }

    putstr("grep ");
    putstr(pat);
    putstr(" ");
    putstr(source);
    putstr(" -> ");
    putdec(hits);
    putstr(" matches\n");
    if hits == 0 {
        1
    } else {
        0
    }
}

pub fn sort() -> u32 {
    static mut SPANS: [(usize, usize); MAX_LINES] = [(0, 0); MAX_LINES];
    static mut ORDER: [usize; MAX_LINES] = [0; MAX_LINES];

    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("sort: usage: sort <file>\n");
        return 1;
    };
    if argc == 1 && is_help_opt(argv[0]) {
        putstr(
            "sort - Sort lines lexicographically\n\n\
Usage: sort [file]\n\n\
Example: sort /tmp/list.txt | uniq\n",
        );
        return 0;
    }
    let path = match &argv[..argc] {
        [path] if !path.is_empty() => Some(*path),
        [] if stdin_is_present() => None,
        _ => {
            putstr("sort: usage: sort <file>\n");
            return 1;
        }
    };
    let source = path.unwrap_or(STDIN_LABEL);
    let data = match load_input(path) {
        Ok(data) => data,
        Err(err) => {
            print_err("sort", source, err);
            return 1;
        }
    };

    let spans = unsafe { &mut *(&raw mut SPANS) };
    let order = unsafe { &mut *(&raw mut ORDER) };
    let n = line_spans(data, spans);
    sort_span_order(data, &spans[..n], order);
    for &idx in &order[..n] {
        let (s, e) = spans[idx];
        write(&data[s..e]);
        write(b"\n");
    }

    putstr("sort ");
    putstr(source);
    putstr(" -> ");
    putdec(n);
    putstr(" lines\n");
    0
}

pub fn uniq() -> u32 {
    static mut SPANS: [(usize, usize); MAX_LINES] = [(0, 0); MAX_LINES];
    static mut KEEP: [bool; MAX_LINES] = [false; MAX_LINES];

    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("uniq: usage: uniq <file>\n");
        return 1;
    };
    if argc == 1 && is_help_opt(argv[0]) {
        putstr(
            "uniq - Filter adjacent duplicate lines\n\n\
Usage: uniq [file]\n\n\
Example: sort /tmp/list.txt | uniq\n",
        );
        return 0;
    }
    let path = match &argv[..argc] {
        [path] if !path.is_empty() => Some(*path),
        [] if stdin_is_present() => None,
        _ => {
            putstr("uniq: usage: uniq <file>\n");
            return 1;
        }
    };
    let source = path.unwrap_or(STDIN_LABEL);
    let data = match load_input(path) {
        Ok(data) => data,
        Err(err) => {
            print_err("uniq", source, err);
            return 1;
        }
    };

    let spans = unsafe { &mut *(&raw mut SPANS) };
    let keep = unsafe { &mut *(&raw mut KEEP) };
    let n = line_spans(data, spans);
    let kept = uniq_adjacent(data, &spans[..n], keep);
    for i in 0..n {
        if !keep[i] {
            continue;
        }
        let (s, e) = spans[i];
        write(&data[s..e]);
        write(b"\n");
    }

    putstr("uniq ");
    putstr(source);
    putstr(" -> ");
    putdec(kept);
    putstr(" lines\n");
    0
}

pub fn cut() -> u32 {
    static mut SPANS: [(usize, usize); MAX_LINES] = [(0, 0); MAX_LINES];

    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("cut: usage: cut -f N <file>\n");
        return 1;
    };
    if argc == 1 && is_help_opt(argv[0]) {
        putstr(concat!(
            "cut - Extract 1-based whitespace-delimited field per line\n\n",
            "Usage: cut -f <N> [file]\n",
            "  -f N  Field number (1-based)\n\n",
            "Example: cut -f 2 /tmp/table.txt\n",
        ));
        return 0;
    }
    let (field_str, path) = match &argv[..argc] {
        ["-f", num, path] if !path.is_empty() => (*num, Some(*path)),
        ["-f", num] if stdin_is_present() => (*num, None),
        _ => {
            putstr("cut: usage: cut -f N <file>\n");
            return 1;
        }
    };
    let Some(field) = parse_pid(field_str).filter(|&n| n >= 1) else {
        putstr("cut: usage: cut -f N <file>\n");
        return 1;
    };
    let source = path.unwrap_or(STDIN_LABEL);
    let data = match load_input(path) {
        Ok(data) => data,
        Err(err) => {
            print_err("cut", source, err);
            return 1;
        }
    };

    let spans = unsafe { &mut *(&raw mut SPANS) };
    let n = line_spans(data, spans);
    for &(s, e) in &spans[..n] {
        write(cut_field(&data[s..e], field));
        write(b"\n");
    }

    putstr("cut ");
    putstr(source);
    putstr(" -> ");
    putdec(n);
    putstr(" lines\n");
    0
}

pub fn tr() -> u32 {
    static mut CHUNK: [u8; 4096] = [0; 4096];

    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("tr: usage: tr <from> <to> <file>\n");
        return 1;
    };
    if argc == 1 && is_help_opt(argv[0]) {
        putstr(
            "tr - Translate characters 1:1 from <from> set to <to> set\n\n\
Usage: tr <from> <to> [file]\n\n\
Example: tr ab AB /tmp/note.txt\n",
        );
        return 0;
    }
    let (from, to, path) = match &argv[..argc] {
        [from, to, path] if !from.is_empty() && !to.is_empty() && !path.is_empty() => {
            (*from, *to, Some(*path))
        }
        [from, to] if !from.is_empty() && !to.is_empty() && stdin_is_present() => {
            (*from, *to, None)
        }
        _ => {
            putstr("tr: usage: tr <from> <to> <file>\n");
            return 1;
        }
    };
    let source = path.unwrap_or(STDIN_LABEL);
    let data = match load_input(path) {
        Ok(data) => data,
        Err(err) => {
            print_err("tr", source, err);
            return 1;
        }
    };

    let chunk = unsafe { &mut *(&raw mut CHUNK) };
    // 即使输入为 0 字节也必须校验 from/to 长度一致。
    if tr_apply(&[], from.as_bytes(), to.as_bytes(), chunk).is_none() {
        putstr("tr: from/to length mismatch (structured, not silent)\n");
        return 1;
    }
    for part in data.chunks(chunk.len()) {
        let Some(n) = tr_apply(part, from.as_bytes(), to.as_bytes(), chunk) else {
            putstr("tr: from/to length mismatch (structured, not silent)\n");
            return 1;
        };
        write(&chunk[..n]);
    }

    putstr("tr ");
    putstr(from);
    putstr(" ");
    putstr(to);
    putstr(" ");
    putstr(source);
    putstr(" -> ");
    putdec(data.len());
    putstr(" bytes\n");
    0
}
