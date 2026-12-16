//! 原生分页与多线程文本过滤命令（`grep` / `sort` / `uniq` / `cut` / `tr`）。
//! - `grep`：支持 `-r/-R` 递归目录并行检索、`-n` 行号、`-c` 计数、`-i` 忽略大小写、`-l` 仅文件名与 `-j <1..8>` 工作线程池；
//! - `sort`：支持 `-r` 逆序、`-n` 数值序、`-u` 去重与 `-j <1..8>` 多线程无锁分块归并排序（扩容至 96 KiB / 2048 行）。

use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::cmd::{
    cut_field, is_help_opt, line_spans, parse_ls_entry, parse_pid, resolve_path, tr_apply,
    uniq_adjacent, ARGC_MAX, FIND_MAX_DEPTH, SHELL_PATH_MAX,
};
use crate::file_readers::{collect_args, print_vfs_cmd_err, read_source, STDIN_LABEL};
use crate::mt_logic::{
    dedup_sorted_indices, grep_line_matches, line_spans_u32, merge_sorted_runs, parse_grep_args,
    parse_sort_args, sort_chunk_indices, GrepArgErr, GrepCmd, SortArgErr, SortCmd, GREP_HELP,
    MT_MAX_JOBS, SORT_HELP,
};
use sos_app::{
    stdin_is_present,
    sync::{FutexCondvar, FutexMutex},
    thread::{self, JoinHandle},
    write,
};
use sos_services::{
    app_vfs::Client,
    console::putstr,
    vfs_protocol::{VFS_OPEN_RDONLY},
};

const LEGACY_MAX_LINES: usize = 256;
const SORT_BUF_CAP: usize = 96 * 1024;
const SORT_MAX_LINES: usize = 2048;
const GREP_QUEUE_CAP: usize = 128;

fn load_input(path: Option<&str>) -> Result<&'static [u8], u32> {
    static mut FILE: [u8; shared::app_fs::CAPACITY] = [0; shared::app_fs::CAPACITY];
    let file = unsafe { &mut *(&raw mut FILE) };
    let total = read_source(&mut Client::new(), path, file)?;
    Ok(&file[..total])
}

fn format_usize_dec(mut v: usize, buf: &mut [u8; 20]) -> &[u8] {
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

// ============================================================================
// 多线程 /bin/grep 实现
// ============================================================================

#[derive(Clone, Copy)]
struct GrepTask {
    path: [u8; SHELL_PATH_MAX],
    len: u8,
    depth: u8,
    dir_only: bool,
}

impl GrepTask {
    const EMPTY: Self = Self {
        path: [0; SHELL_PATH_MAX],
        len: 0,
        depth: 0,
        dir_only: false,
    };

    fn from_bytes(p: &[u8], depth: u8, dir_only: bool) -> Option<Self> {
        if p.is_empty() || p.len() > SHELL_PATH_MAX {
            return None;
        }
        let mut out = Self::EMPTY;
        out.path[..p.len()].copy_from_slice(p);
        out.len = p.len() as u8;
        out.depth = depth;
        out.dir_only = dir_only;
        Some(out)
    }

    #[inline]
    fn as_bytes(&self) -> &[u8] {
        &self.path[..self.len as usize]
    }

    #[inline]
    fn as_str(&self) -> &str {
        core::str::from_utf8(self.as_bytes()).unwrap_or("")
    }
}

struct GrepQueue {
    ring: [GrepTask; GREP_QUEUE_CAP],
    head: usize,
    count: usize,
    active_workers: usize,
    done: bool,
}

impl GrepQueue {
    const fn new() -> Self {
        Self {
            ring: [GrepTask::EMPTY; GREP_QUEUE_CAP],
            head: 0,
            count: 0,
            active_workers: 0,
            done: false,
        }
    }

    fn reset(&mut self) {
        self.head = 0;
        self.count = 0;
        self.active_workers = 0;
        self.done = false;
    }

    fn push(&mut self, task: GrepTask) -> bool {
        if self.count >= GREP_QUEUE_CAP {
            return false;
        }
        let idx = (self.head + self.count) % GREP_QUEUE_CAP;
        self.ring[idx] = task;
        self.count += 1;
        true
    }

    fn pop(&mut self) -> Option<GrepTask> {
        if self.count == 0 {
            return None;
        }
        let task = self.ring[self.head];
        self.head = (self.head + 1) % GREP_QUEUE_CAP;
        self.count -= 1;
        Some(task)
    }
}

struct GrepSharedConfig {
    pat: [u8; 256],
    pat_len: usize,
    recursive: bool,
    line_number: bool,
    count_only: bool,
    ignore_case: bool,
    files_with_matches: bool,
    show_filename: bool,
}

impl GrepSharedConfig {
    const fn new() -> Self {
        Self {
            pat: [0; 256],
            pat_len: 0,
            recursive: false,
            line_number: false,
            count_only: false,
            ignore_case: false,
            files_with_matches: false,
            show_filename: false,
        }
    }

    #[inline]
    fn pattern(&self) -> &[u8] {
        &self.pat[..self.pat_len]
    }
}

static GREP_QUEUE: FutexMutex<GrepQueue> = FutexMutex::new(GrepQueue::new());
static GREP_CV: FutexCondvar = FutexCondvar::new();
static GREP_OUT_LOCK: FutexMutex<()> = FutexMutex::new(());
static mut GREP_CFG: GrepSharedConfig = GrepSharedConfig::new();
static GREP_TOTAL_HITS: AtomicUsize = AtomicUsize::new(0);
static GREP_HAD_ERR: AtomicBool = AtomicBool::new(false);

fn grep_emit_match_line(
    cfg: &GrepSharedConfig,
    label: Option<&[u8]>,
    lineno: usize,
    line: &[u8],
) {
    let mut out = [0u8; 768];
    let mut pos = 0usize;
    if let Some(p) = label {
        let take = p.len().min(out.len().saturating_sub(pos + 2));
        out[pos..pos + take].copy_from_slice(&p[..take]);
        pos += take;
        out[pos] = b':';
        pos += 1;
    }
    if cfg.line_number {
        let mut nbuf = [0u8; 20];
        let digits = format_usize_dec(lineno, &mut nbuf);
        let take = digits.len().min(out.len().saturating_sub(pos + 2));
        out[pos..pos + take].copy_from_slice(&digits[..take]);
        pos += take;
        out[pos] = b':';
        pos += 1;
    }
    let _guard = GREP_OUT_LOCK.lock();
    if pos + line.len() < out.len() {
        out[pos..pos + line.len()].copy_from_slice(line);
        pos += line.len();
        out[pos] = b'\n';
        pos += 1;
        write(&out[..pos]);
    } else {
        if pos > 0 {
            write(&out[..pos]);
        }
        write(line);
        write(b"\n");
    }
}

fn grep_emit_file_summary(cfg: &GrepSharedConfig, path: &[u8], hits: usize) {
    if cfg.files_with_matches {
        if hits > 0 {
            let mut out = [0u8; SHELL_PATH_MAX + 2];
            let n = path.len().min(SHELL_PATH_MAX);
            out[..n].copy_from_slice(&path[..n]);
            out[n] = b'\n';
            let _guard = GREP_OUT_LOCK.lock();
            write(&out[..n + 1]);
        }
    } else if cfg.count_only {
        let mut out = [0u8; SHELL_PATH_MAX + 24];
        let mut pos = 0usize;
        if cfg.show_filename {
            let n = path.len().min(SHELL_PATH_MAX);
            out[..n].copy_from_slice(&path[..n]);
            pos += n;
            out[pos] = b':';
            pos += 1;
        }
        let mut nbuf = [0u8; 20];
        let digits = format_usize_dec(hits, &mut nbuf);
        out[pos..pos + digits.len()].copy_from_slice(digits);
        pos += digits.len();
        out[pos] = b'\n';
        pos += 1;
        let _guard = GREP_OUT_LOCK.lock();
        write(&out[..pos]);
    }
}

fn grep_scan_file(vfs: &mut Client, cfg: &GrepSharedConfig, path_str: &str) {
    let mut in_buf = [0u8; 4096];
    let mut line_buf = [0u8; 1024];
    let (fd, _) = match vfs.open(path_str.as_bytes(), VFS_OPEN_RDONLY) {
        Ok(v) => v,
        Err(code) => {
            let _guard = GREP_OUT_LOCK.lock();
            print_vfs_cmd_err("grep", path_str, code, false);
            GREP_HAD_ERR.store(true, Ordering::Relaxed);
            return;
        }
    };

    let pat = cfg.pattern();
    let label = cfg.show_filename.then_some(path_str.as_bytes());
    let mut line_len = 0usize;
    let mut lineno = 0usize;
    let mut hits = 0usize;
    let mut stop_early = false;

    loop {
        if sos_app::is_stdout_broken_pipe() {
            break;
        }
        let got = match vfs.read_fd(fd, &mut in_buf) {
            Ok((n, _)) => n,
            Err(code) => {
                let _ = vfs.close(fd);
                let _guard = GREP_OUT_LOCK.lock();
                print_vfs_cmd_err("grep", path_str, code, false);
                GREP_HAD_ERR.store(true, Ordering::Relaxed);
                return;
            }
        };
        if got == 0 {
            break;
        }
        for &b in &in_buf[..got] {
            if b == b'\n' {
                lineno += 1;
                if grep_line_matches(&line_buf[..line_len], pat, cfg.ignore_case) {
                    hits += 1;
                    if cfg.files_with_matches {
                        stop_early = true;
                        break;
                    }
                    if !cfg.count_only {
                        grep_emit_match_line(cfg, label, lineno, &line_buf[..line_len]);
                    }
                }
                line_len = 0;
                if sos_app::is_stdout_broken_pipe() {
                    stop_early = true;
                    break;
                }
            } else if line_len < line_buf.len() {
                line_buf[line_len] = b;
                line_len += 1;
            }
        }
        if stop_early || got < in_buf.len() {
            break;
        }
    }

    if !stop_early && line_len > 0 {
        lineno += 1;
        if grep_line_matches(&line_buf[..line_len], pat, cfg.ignore_case) {
            hits += 1;
            if !cfg.files_with_matches && !cfg.count_only {
                grep_emit_match_line(cfg, label, lineno, &line_buf[..line_len]);
            }
        }
    }
    let _ = vfs.close(fd);

    if hits > 0 {
        GREP_TOTAL_HITS.fetch_add(hits, Ordering::Relaxed);
    }
    if cfg.files_with_matches || cfg.count_only {
        grep_emit_file_summary(cfg, path_str.as_bytes(), hits);
    }
}

fn grep_expand_dir(vfs: &mut Client, cfg: &GrepSharedConfig, task: &GrepTask) {
    if (task.depth as usize) >= FIND_MAX_DEPTH {
        return;
    }
    let mut listing = [0u8; 2048];
    let dir_bytes = task.as_bytes();
    let (len, _) = match vfs.list_entries(dir_bytes, &mut listing) {
        Ok(v) => v,
        Err(code) => {
            if task.depth == 0 {
                let _guard = GREP_OUT_LOCK.lock();
                print_vfs_cmd_err("grep", task.as_str(), code, false);
                GREP_HAD_ERR.store(true, Ordering::Relaxed);
            }
            return;
        }
    };

    let mut i = 0usize;
    let mut pushed_any = false;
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
        let mut child_buf = [0u8; SHELL_PATH_MAX];
        let cl = resolve_path(dir_bytes, name, &mut child_buf);
        if cl == 0 {
            continue;
        }
        if is_dir {
            if (task.depth as usize) + 1 < FIND_MAX_DEPTH {
                if let Some(sub_task) = GrepTask::from_bytes(&child_buf[..cl], task.depth + 1, true)
                {
                    let enqueued = {
                        let mut q = GREP_QUEUE.lock();
                        q.push(sub_task)
                    };
                    if enqueued {
                        pushed_any = true;
                    } else {
                        grep_expand_dir(vfs, cfg, &sub_task);
                    }
                }
            }
        } else if let Some(file_task) =
            GrepTask::from_bytes(&child_buf[..cl], task.depth + 1, false)
        {
            let enqueued = {
                let mut q = GREP_QUEUE.lock();
                q.push(file_task)
            };
            if enqueued {
                pushed_any = true;
            } else {
                grep_scan_file(vfs, cfg, file_task.as_str());
            }
        }
    }
    if pushed_any {
        GREP_CV.notify_all_on(&GREP_QUEUE);
    }
}

fn grep_worker_loop() {
    // SAFETY: GREP_CFG 在派生工作线程前初始化完毕，工作线程运行期间保持只读。
    let cfg = unsafe { &*(&raw const GREP_CFG) };
    let mut vfs = Client::new();

    loop {
        let task = {
            let mut q = GREP_QUEUE.lock();
            loop {
                if sos_app::is_stdout_broken_pipe() {
                    q.done = true;
                    GREP_CV.notify_all_on(&GREP_QUEUE);
                    return;
                }
                if let Some(t) = q.pop() {
                    q.active_workers += 1;
                    break t;
                }
                if q.done || q.active_workers == 0 {
                    q.done = true;
                    GREP_CV.notify_all_on(&GREP_QUEUE);
                    return;
                }
                q = GREP_CV.wait(q);
            }
        };

        if cfg.recursive {
            if task.dir_only {
                grep_expand_dir(&mut vfs, cfg, &task);
            } else {
                match vfs.stat(task.as_bytes()) {
                    Ok(st) if st.kind == 2 => grep_expand_dir(&mut vfs, cfg, &task),
                    Ok(_) => grep_scan_file(&mut vfs, cfg, task.as_str()),
                    Err(code) => {
                        let _guard = GREP_OUT_LOCK.lock();
                        print_vfs_cmd_err("grep", task.as_str(), code, false);
                        GREP_HAD_ERR.store(true, Ordering::Relaxed);
                    }
                }
            }
        } else {
            grep_scan_file(&mut vfs, cfg, task.as_str());
        }

        let mut q = GREP_QUEUE.lock();
        q.active_workers = q.active_workers.saturating_sub(1);
        if q.count == 0 && q.active_workers == 0 {
            q.done = true;
            GREP_CV.notify_all_on(&GREP_QUEUE);
        }
    }
}

fn grep_stream_stdin(cfg: &GrepSharedConfig) -> u32 {
    let mut in_buf = [0u8; 4096];
    let mut line_buf = [0u8; 2048];
    let pat = cfg.pattern();
    let label = cfg.show_filename.then_some(&b"(standard input)"[..]);
    let mut line_len = 0usize;
    let mut lineno = 0usize;
    let mut hits = 0usize;

    'outer: loop {
        let got = sos_app::read(&mut in_buf);
        if got == 0 {
            break;
        }
        for &b in &in_buf[..got] {
            if b == b'\n' {
                lineno += 1;
                if grep_line_matches(&line_buf[..line_len], pat, cfg.ignore_case) {
                    hits += 1;
                    if cfg.files_with_matches {
                        write(b"(standard input)\n");
                        return 0;
                    }
                    if !cfg.count_only {
                        grep_emit_match_line(cfg, label, lineno, &line_buf[..line_len]);
                    }
                }
                line_len = 0;
                if sos_app::is_stdout_broken_pipe() {
                    break 'outer;
                }
            } else if line_len < line_buf.len() {
                line_buf[line_len] = b;
                line_len += 1;
            }
        }
    }
    if line_len > 0 && !sos_app::is_stdout_broken_pipe() {
        lineno += 1;
        if grep_line_matches(&line_buf[..line_len], pat, cfg.ignore_case) {
            hits += 1;
            if cfg.files_with_matches {
                write(b"(standard input)\n");
                return 0;
            }
            if !cfg.count_only {
                grep_emit_match_line(cfg, label, lineno, &line_buf[..line_len]);
            }
        }
    }
    if cfg.count_only {
        grep_emit_file_summary(cfg, STDIN_LABEL.as_bytes(), hits);
    }
    if hits == 0 {
        1
    } else {
        0
    }
}

pub fn grep() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("grep: usage: grep [-r|-n|-c|-i|-l] [-j N] <pat> [path...]\n");
        return 1;
    };
    let opts = match parse_grep_args(&argv[..argc]) {
        Ok(GrepCmd::Help) => {
            putstr(GREP_HELP);
            return 0;
        }
        Ok(GrepCmd::Run(o)) => o,
        Err(GrepArgErr::UnknownOption(ch)) => {
            putstr("grep: unknown option -");
            if let Ok(s) = core::str::from_utf8(&[ch]) {
                putstr(s);
            }
            putstr("\n");
            return 1;
        }
        Err(GrepArgErr::Usage) => {
            putstr("grep: usage: grep [-r|-n|-c|-i|-l] [-j N] <pat> [path...]\n");
            return 1;
        }
    };

    if opts.pattern.len() > 256 {
        putstr("grep: pattern too long\n");
        return 1;
    }

    let use_stdin =
        opts.path_count == 0 || (opts.path_count == 1 && opts.paths[0] == "-" && !opts.recursive);
    if use_stdin {
        if opts.recursive || !stdin_is_present() {
            putstr("grep: usage: grep [-r|-n|-c|-i|-l] [-j N] <pat> [path...]\n");
            return 1;
        }
    }

    // SAFETY: 主线程在派生任何工作线程前独占初始化全局只读配置。
    let cfg = unsafe { &mut *(&raw mut GREP_CFG) };
    cfg.pat[..opts.pattern.len()].copy_from_slice(opts.pattern.as_bytes());
    cfg.pat_len = opts.pattern.len();
    cfg.recursive = opts.recursive;
    cfg.line_number = opts.line_number;
    cfg.count_only = opts.count_only;
    cfg.ignore_case = opts.ignore_case;
    cfg.files_with_matches = opts.files_with_matches;
    cfg.show_filename = opts.recursive || opts.path_count > 1;

    if use_stdin {
        return grep_stream_stdin(cfg);
    }

    GREP_TOTAL_HITS.store(0, Ordering::Relaxed);
    GREP_HAD_ERR.store(false, Ordering::Relaxed);
    {
        let mut q = GREP_QUEUE.lock();
        q.reset();
        for &p in &opts.paths[..opts.path_count] {
            let Some(task) = GrepTask::from_bytes(p.as_bytes(), 0, false) else {
                print_vfs_cmd_err("grep", p, sos_services::vfs_protocol::ERR_NAMETOOLONG, false);
                GREP_HAD_ERR.store(true, Ordering::Relaxed);
                continue;
            };
            let _ = q.push(task);
        }
    }

    let want_workers = if !opts.recursive && opts.path_count <= 1 {
        1
    } else {
        opts.jobs.min(MT_MAX_JOBS)
    };

    let mut handles: [Option<JoinHandle>; MT_MAX_JOBS] = [const { None }; MT_MAX_JOBS];
    let mut spawned = 0usize;
    if want_workers > 1 {
        for slot in handles.iter_mut().take(want_workers - 1) {
            if let Ok(h) = thread::spawn(grep_worker_loop) {
                *slot = Some(h);
                spawned += 1;
            }
        }
    }

    // 主线程同时作为第 0 号工作线程参与消费，避免单文件或线程槽紧缺时发生空转等待。
    grep_worker_loop();

    for h in handles.iter_mut().take(spawned) {
        if let Some(handle) = h.take() {
            let _ = handle.join();
        }
    }

    if GREP_HAD_ERR.load(Ordering::Relaxed) || GREP_TOTAL_HITS.load(Ordering::Relaxed) == 0 {
        1
    } else {
        0
    }
}

// ============================================================================
// 多线程 /bin/sort 实现（无锁分块并行归并排序）
// ============================================================================

struct SortSharedState {
    data_len: usize,
    numeric: bool,
    reverse: bool,
    chunks: [(usize, usize); MT_MAX_JOBS],
}

static mut SORT_BUF: [u8; SORT_BUF_CAP] = [0; SORT_BUF_CAP];
static mut SORT_SPANS: [(u32, u32); SORT_MAX_LINES] = [(0, 0); SORT_MAX_LINES];
static mut SORT_ORDER: [u16; SORT_MAX_LINES] = [0; SORT_MAX_LINES];
static mut SORT_SCRATCH: [u16; SORT_MAX_LINES] = [0; SORT_MAX_LINES];
static mut SORT_STATE: SortSharedState = SortSharedState {
    data_len: 0,
    numeric: false,
    reverse: false,
    chunks: [(0, 0); MT_MAX_JOBS],
};

fn load_sort_input(path: Option<&str>, out: &mut [u8]) -> Result<usize, u32> {
    match path {
        Some(p) => {
            let mut vfs = Client::new();
            let (fd, _) = vfs.open(p.as_bytes(), VFS_OPEN_RDONLY)?;
            let mut total = 0usize;
            while total < out.len() {
                let want = (out.len() - total).min(16 * 1024);
                match vfs.read_fd(fd, &mut out[total..total + want]) {
                    Ok((0, _)) => break,
                    Ok((n, _)) => {
                        total += n;
                        if n < want {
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
            Ok(total)
        }
        None => {
            let mut total = 0usize;
            while total < out.len() {
                let got = sos_app::read(&mut out[total..]);
                if got == 0 {
                    break;
                }
                total += got;
            }
            Ok(total)
        }
    }
}

fn sort_worker_chunk(worker_idx: usize) {
    // SAFETY: 各 worker_idx 严格对应互不重叠的 `[start..end)` 下标子区间，
    // `SORT_BUF`、`SORT_SPANS` 与 `SORT_STATE` 在并行阶段完全只读。
    unsafe {
        let st = &*(&raw const SORT_STATE);
        let (start, end) = st.chunks[worker_idx];
        if end <= start + 1 {
            return;
        }
        let data = &(&*(&raw const SORT_BUF))[..st.data_len];
        let spans = &*(&raw const SORT_SPANS);
        let order_ptr = (&raw mut SORT_ORDER).cast::<u16>().add(start);
        let scratch_ptr = (&raw mut SORT_SCRATCH).cast::<u16>().add(start);
        let len = end - start;
        let order_slice = core::slice::from_raw_parts_mut(order_ptr, len);
        let scratch_slice = core::slice::from_raw_parts_mut(scratch_ptr, len);
        sort_chunk_indices(
            data,
            spans,
            order_slice,
            scratch_slice,
            st.numeric,
            st.reverse,
        );
    }
}

pub fn sort() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("sort: usage: sort [-r|-n|-u] [-j N] [file]\n");
        return 1;
    };
    let opts = match parse_sort_args(&argv[..argc]) {
        Ok(SortCmd::Help) => {
            putstr(SORT_HELP);
            return 0;
        }
        Ok(SortCmd::Run(o)) => o,
        Err(SortArgErr::UnknownOption(ch)) => {
            putstr("sort: unknown option -");
            if let Ok(s) = core::str::from_utf8(&[ch]) {
                putstr(s);
            }
            putstr("\n");
            return 1;
        }
        Err(SortArgErr::Usage) => {
            putstr("sort: usage: sort [-r|-n|-u] [-j N] [file]\n");
            return 1;
        }
    };

    if opts.path.is_none() && !stdin_is_present() {
        putstr("sort: usage: sort [-r|-n|-u] [-j N] [file]\n");
        return 1;
    }

    let source = opts.path.unwrap_or(STDIN_LABEL);
    // SAFETY: 主线程在派生子线程前独占加载输入并构建行索引表。
    let buf = unsafe { &mut *(&raw mut SORT_BUF) };
    let total = match load_sort_input(opts.path, buf) {
        Ok(n) => n,
        Err(code) => {
            print_vfs_cmd_err("sort", source, code, false);
            return 1;
        }
    };
    if total == 0 {
        return 0;
    }

    let data = &buf[..total];
    let spans = unsafe { &mut *(&raw mut SORT_SPANS) };
    let n = line_spans_u32(data, spans);
    if n == 0 {
        return 0;
    }
    let order = unsafe { &mut *(&raw mut SORT_ORDER) };
    for (i, slot) in order[..n].iter_mut().enumerate() {
        *slot = i as u16;
    }

    let workers = if opts.jobs <= 1 || n < 4 {
        1
    } else {
        opts.jobs.min(MT_MAX_JOBS).min(n / 2)
    };

    let mut bounds = [(0usize, 0usize); MT_MAX_JOBS];
    let base_chunk = n / workers;
    let extra = n % workers;
    let mut cur = 0usize;
    for (w, b) in bounds.iter_mut().enumerate().take(workers) {
        let len = base_chunk + usize::from(w < extra);
        *b = (cur, cur + len);
        cur += len;
    }

    unsafe {
        let st = &mut *(&raw mut SORT_STATE);
        st.data_len = total;
        st.numeric = opts.numeric;
        st.reverse = opts.reverse;
        st.chunks = bounds;
    }

    let mut handles: [Option<JoinHandle>; MT_MAX_JOBS] = [const { None }; MT_MAX_JOBS];
    for w in 1..workers {
        match thread::spawn(move || sort_worker_chunk(w)) {
            Ok(h) => handles[w] = Some(h),
            Err(_) => sort_worker_chunk(w),
        }
    }
    sort_worker_chunk(0);

    for slot in handles.iter_mut().take(workers).skip(1) {
        if let Some(h) = slot.take() {
            let _ = h.join();
        }
    }

    // 顺序稳定归并各工作线程产出的有序分块。
    let scratch = unsafe { &mut *(&raw mut SORT_SCRATCH) };
    let mut merged_end = bounds[0].1;
    for &(_, next_end) in bounds.iter().take(workers).skip(1) {
        if next_end > merged_end {
            merge_sorted_runs(
                data,
                &spans[..n],
                &order[..merged_end],
                &order[merged_end..next_end],
                &mut scratch[..next_end],
                opts.numeric,
                opts.reverse,
            );
            order[..next_end].copy_from_slice(&scratch[..next_end]);
            merged_end = next_end;
        }
    }

    let final_count = if opts.unique {
        dedup_sorted_indices(data, &spans[..n], &mut order[..n], opts.numeric)
    } else {
        n
    };

    // 4 KiB 聚合输出缓冲，显著降低管道与串口写系统调用次数。
    let mut out_buf = [0u8; 4096];
    let mut out_len = 0usize;
    for &idx in &order[..final_count] {
        if sos_app::is_stdout_broken_pipe() {
            return 0;
        }
        let (s, e) = spans[idx as usize];
        let line = &data[s as usize..e as usize];
        if line.len() + 1 <= out_buf.len() - out_len {
            out_buf[out_len..out_len + line.len()].copy_from_slice(line);
            out_len += line.len();
            out_buf[out_len] = b'\n';
            out_len += 1;
        } else {
            if out_len > 0 {
                write(&out_buf[..out_len]);
                out_len = 0;
            }
            if line.len() + 1 <= out_buf.len() {
                out_buf[..line.len()].copy_from_slice(line);
                out_buf[line.len()] = b'\n';
                out_len = line.len() + 1;
            } else {
                write(line);
                write(b"\n");
            }
        }
    }
    if out_len > 0 {
        write(&out_buf[..out_len]);
    }
    0
}

pub fn uniq() -> u32 {
    static mut SPANS: [(usize, usize); LEGACY_MAX_LINES] = [(0, 0); LEGACY_MAX_LINES];
    static mut KEEP: [bool; LEGACY_MAX_LINES] = [false; LEGACY_MAX_LINES];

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
            print_vfs_cmd_err("uniq", source, err, false);
            return 1;
        }
    };

    let spans = unsafe { &mut *(&raw mut SPANS) };
    let keep = unsafe { &mut *(&raw mut KEEP) };
    let n = line_spans(data, spans);
    let _ = uniq_adjacent(data, &spans[..n], keep);
    for i in 0..n {
        if !keep[i] {
            continue;
        }
        let (s, e) = spans[i];
        write(&data[s..e]);
        write(b"\n");
    }
    0
}

pub fn cut() -> u32 {
    static mut SPANS: [(usize, usize); LEGACY_MAX_LINES] = [(0, 0); LEGACY_MAX_LINES];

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
            print_vfs_cmd_err("cut", source, err, false);
            return 1;
        }
    };

    let spans = unsafe { &mut *(&raw mut SPANS) };
    let n = line_spans(data, spans);
    for &(s, e) in &spans[..n] {
        write(cut_field(&data[s..e], field));
        write(b"\n");
    }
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
    let chunk = unsafe { &mut *(&raw mut CHUNK) };
    if tr_apply(&[], from.as_bytes(), to.as_bytes(), chunk).is_none() {
        putstr("tr: from/to length mismatch\n");
        return 1;
    }
    if path.is_none() {
        static mut IN_BUF: [u8; 4096] = [0; 4096];
        let in_buf = unsafe { &mut *(&raw mut IN_BUF) };
        loop {
            let got = sos_app::read(in_buf);
            if got == 0 {
                break;
            }
            let Some(n) = tr_apply(&in_buf[..got], from.as_bytes(), to.as_bytes(), chunk) else {
                putstr("tr: from/to length mismatch\n");
                return 1;
            };
            write(&chunk[..n]);
            if sos_app::is_stdout_broken_pipe() {
                break;
            }
        }
        return 0;
    }
    let data = match load_input(path) {
        Ok(data) => data,
        Err(err) => {
            print_vfs_cmd_err("tr", source, err, false);
            return 1;
        }
    };

    for part in data.chunks(chunk.len()) {
        let Some(n) = tr_apply(part, from.as_bytes(), to.as_bytes(), chunk) else {
            putstr("tr: from/to length mismatch\n");
            return 1;
        };
        write(&chunk[..n]);
    }
    0
}
