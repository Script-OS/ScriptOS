//! 新增多线程实用 Linux `/bin` 应用（`du` / `lz4` / `stress`）：
//! - `/bin/du`：基于 `FutexMutex` + `FutexCondvar` 共享目录工作队列的并行磁盘空间统计工具；
//! - `/bin/lz4`：`pz4` 风格多线程 8×8KiB 条带并行 LZ4 块压缩/解压与 256-bit BLAKE3 完整性校验工具；
//! - `/bin/stress`：`stress-ng` / `sysbench` 风格异构多线程（RV64V 计算 / ACCEL 弹性栈 / Futex REQUEUE / 并发 VFS I/O）压测与实时演示工具。

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::cmd::{
    line_spans, parse_ls_entry, resolve_path, sort_span_order, ARGC_MAX, FIND_MAX_DEPTH,
    SHELL_PATH_MAX,
};
use crate::file_readers::{collect_args, print_vfs_cmd_err};
use crate::mt_logic::{
    derive_lz4_dst_path, format_du_size, lz4_compress_block, lz4_decompress_block, parse_du_args,
    parse_lz4_args, parse_stress_args, DuArgErr, DuCmd, Lz4ArgErr, Lz4Cmd, StressArgErr,
    StressCmd, DU_HELP, LZ4_BLOCK_SIZE, LZ4_FRAME_MAGIC, LZ4_HASH_SLOTS, LZ4_HELP,
    LZ4_RAW_BLOCK_FLAG, MT_MAX_JOBS, STRESS_HELP, STRESS_MAX_THREADS,
};
use shared::{ISA_TAG_ACCEL, ISA_TAG_RV64GC, ISA_TAG_RV64V};
use sos_app::{
    monotonic_ticks,
    sync::{FutexCondvar, FutexMutex},
    thread::{self, JoinHandle},
    write, yield_wait,
};
use sos_services::{
    app_vfs::Client,
    console::putstr,
    syscall,
    vfs_protocol::{
        ERR_ISDIR, VFS_OPEN_CREAT, VFS_OPEN_RDONLY, VFS_OPEN_TRUNC, VFS_OPEN_WRONLY,
    },
};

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

fn write_u64_stdout(v: u64) {
    let mut buf = [0u8; 20];
    write(format_u64_dec(v, &mut buf));
}

// ============================================================================
// 1. /bin/du —— 多线程共享目录工作队列并行磁盘空间分析
// ============================================================================

const MAX_DU_NODES: usize = 256;
const DU_NO_PARENT: u16 = u16::MAX;
const DU_LIST_CAP: usize = 2048;
const DU_MAX_DIR_ENTRIES: usize = 128;

#[derive(Clone, Copy)]
struct DuNode {
    path: [u8; SHELL_PATH_MAX],
    path_len: u8,
    is_dir: bool,
    depth: u8,
    parent: u16,
    own_bytes: u64,
    total_bytes: u64,
}

impl DuNode {
    const EMPTY: Self = Self {
        path: [0; SHELL_PATH_MAX],
        path_len: 0,
        is_dir: false,
        depth: 0,
        parent: DU_NO_PARENT,
        own_bytes: 0,
        total_bytes: 0,
    };

    #[inline]
    fn path_bytes(&self) -> &[u8] {
        &self.path[..self.path_len as usize]
    }
}

struct DuSharedState {
    nodes: [DuNode; MAX_DU_NODES],
    node_count: usize,
    queue: [u16; MAX_DU_NODES],
    q_head: usize,
    q_count: usize,
    active_workers: usize,
    done: bool,
    all_files: bool,
    had_err: bool,
}

impl DuSharedState {
    const fn new() -> Self {
        Self {
            nodes: [DuNode::EMPTY; MAX_DU_NODES],
            node_count: 0,
            queue: [0; MAX_DU_NODES],
            q_head: 0,
            q_count: 0,
            active_workers: 0,
            done: false,
            all_files: false,
            had_err: false,
        }
    }

    fn reset(&mut self, all_files: bool) {
        self.node_count = 0;
        self.q_head = 0;
        self.q_count = 0;
        self.active_workers = 0;
        self.done = false;
        self.all_files = all_files;
        self.had_err = false;
    }

    fn alloc_node(
        &mut self,
        path: &[u8],
        is_dir: bool,
        depth: u8,
        parent: u16,
        own_bytes: u64,
    ) -> Option<u16> {
        if self.node_count >= MAX_DU_NODES || path.is_empty() || path.len() > SHELL_PATH_MAX {
            return None;
        }
        let idx = self.node_count;
        let mut node = DuNode::EMPTY;
        node.path[..path.len()].copy_from_slice(path);
        node.path_len = path.len() as u8;
        node.is_dir = is_dir;
        node.depth = depth;
        node.parent = parent;
        node.own_bytes = own_bytes;
        node.total_bytes = own_bytes;
        self.nodes[idx] = node;
        self.node_count += 1;
        Some(idx as u16)
    }

    fn push_dir(&mut self, node_idx: u16) {
        if self.q_count < MAX_DU_NODES {
            let slot = (self.q_head + self.q_count) % MAX_DU_NODES;
            self.queue[slot] = node_idx;
            self.q_count += 1;
        }
    }

    fn pop_dir(&mut self) -> Option<u16> {
        if self.q_count == 0 {
            return None;
        }
        let idx = self.queue[self.q_head];
        self.q_head = (self.q_head + 1) % MAX_DU_NODES;
        self.q_count -= 1;
        Some(idx)
    }
}

static DU_STATE: FutexMutex<DuSharedState> = FutexMutex::new(DuSharedState::new());
static DU_CV: FutexCondvar = FutexCondvar::new();
static DU_ERR_LOCK: FutexMutex<()> = FutexMutex::new(());

/// 当目录树节点总数超过 `MAX_DU_NODES` 时的无损字节累计回退路径（不丢任何深层子树容量）。
fn du_sum_overflow_subtree(vfs: &mut Client, dir: &[u8], depth: usize) -> u64 {
    if depth >= FIND_MAX_DEPTH {
        return 0;
    }
    let mut listing = [0u8; DU_LIST_CAP];
    let Ok((len, _)) = vfs.list_entries(dir, &mut listing) else {
        return 0;
    };
    let mut acc = 0u64;
    let mut i = 0usize;
    while i < len {
        let start = i;
        while i < len && listing[i] != b'\n' {
            i += 1;
        }
        let line = &listing[start..i];
        if i < len {
            i += 1;
        }
        let Some((name, is_dir_hint)) = parse_ls_entry(line) else {
            continue;
        };
        let mut child = [0u8; SHELL_PATH_MAX];
        let cl = resolve_path(dir, name, &mut child);
        if cl == 0 {
            continue;
        }
        if is_dir_hint {
            acc = acc.saturating_add(du_sum_overflow_subtree(vfs, &child[..cl], depth + 1));
        } else if let Ok(st) = vfs.stat(&child[..cl]) {
            if st.kind == 2 {
                acc = acc.saturating_add(du_sum_overflow_subtree(vfs, &child[..cl], depth + 1));
            } else {
                acc = acc.saturating_add(st.size);
            }
        }
    }
    acc
}

fn du_worker_loop() {
    let mut vfs = Client::new();
    let mut listing = [0u8; DU_LIST_CAP];
    let mut spans = [(0usize, 0usize); DU_MAX_DIR_ENTRIES];
    let mut order = [0usize; DU_MAX_DIR_ENTRIES];

    loop {
        let (dir_idx, dir_path, dir_len, depth, all_files) = {
            let mut st = DU_STATE.lock();
            loop {
                if let Some(idx) = st.pop_dir() {
                    st.active_workers += 1;
                    let node = &st.nodes[idx as usize];
                    break (
                        idx,
                        node.path,
                        node.path_len as usize,
                        node.depth,
                        st.all_files,
                    );
                }
                if st.done || st.active_workers == 0 {
                    st.done = true;
                    DU_CV.notify_all_on(&DU_STATE);
                    return;
                }
                st = DU_CV.wait(st);
            }
        };

        let mut pushed_dirs = false;
        let mut direct_bytes = 0u64;

        if (depth as usize) < FIND_MAX_DEPTH {
            let dir_slice = &dir_path[..dir_len];
            match vfs.list_entries(dir_slice, &mut listing) {
                Ok((len, _)) => {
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
                        let (s, e) = spans[ord_idx];
                        let Some((name, is_dir_hint)) = parse_ls_entry(&listing[s..e]) else {
                            continue;
                        };
                        let mut child = [0u8; SHELL_PATH_MAX];
                        let cl = resolve_path(dir_slice, name, &mut child);
                        if cl == 0 {
                            continue;
                        }
                        let child_slice = &child[..cl];
                        let (is_dir, fsize) = if is_dir_hint {
                            (true, 0u64)
                        } else {
                            match vfs.stat(child_slice) {
                                Ok(st) if st.kind == 2 => (true, 0u64),
                                Ok(st) => (false, st.size),
                                Err(_) => continue,
                            }
                        };

                        if is_dir {
                            if (depth as usize) + 1 < FIND_MAX_DEPTH {
                                let allocated = {
                                    let mut st = DU_STATE.lock();
                                    let id = st.alloc_node(
                                        child_slice,
                                        true,
                                        depth + 1,
                                        dir_idx,
                                        0,
                                    );
                                    if let Some(cid) = id {
                                        st.push_dir(cid);
                                    }
                                    id
                                };
                                if allocated.is_some() {
                                    pushed_dirs = true;
                                } else {
                                    direct_bytes = direct_bytes.saturating_add(
                                        du_sum_overflow_subtree(
                                            &mut vfs,
                                            child_slice,
                                            (depth as usize) + 1,
                                        ),
                                    );
                                }
                            }
                        } else if all_files {
                            let allocated = {
                                let mut st = DU_STATE.lock();
                                st.alloc_node(child_slice, false, depth + 1, dir_idx, fsize)
                            };
                            if allocated.is_none() {
                                direct_bytes = direct_bytes.saturating_add(fsize);
                            }
                        } else {
                            direct_bytes = direct_bytes.saturating_add(fsize);
                        }
                    }
                }
                Err(code) => {
                    if depth == 0 {
                        let _g = DU_ERR_LOCK.lock();
                        if let Ok(s) = core::str::from_utf8(dir_slice) {
                            print_vfs_cmd_err("du", s, code, false);
                        }
                        DU_STATE.lock().had_err = true;
                    }
                }
            }
        }

        let mut st = DU_STATE.lock();
        if direct_bytes > 0 {
            let slot = &mut st.nodes[dir_idx as usize];
            slot.own_bytes = slot.own_bytes.saturating_add(direct_bytes);
        }
        st.active_workers = st.active_workers.saturating_sub(1);
        if pushed_dirs {
            DU_CV.notify_all_on(&DU_STATE);
        } else if st.q_count == 0 && st.active_workers == 0 {
            st.done = true;
            DU_CV.notify_all_on(&DU_STATE);
        }
    }
}

fn du_emit_node(node: &DuNode, human: bool, raw_bytes: bool) {
    if sos_app::is_stdout_broken_pipe() {
        return;
    }
    let mut sbuf = [0u8; 24];
    let formatted = format_du_size(node.total_bytes, human, raw_bytes, &mut sbuf);
    let mut line = [0u8; SHELL_PATH_MAX + 32];
    let mut pos = 0usize;
    line[pos..pos + formatted.len()].copy_from_slice(formatted);
    pos += formatted.len();
    line[pos] = b'\t';
    pos += 1;
    let p = node.path_bytes();
    line[pos..pos + p.len()].copy_from_slice(p);
    pos += p.len();
    line[pos] = b'\n';
    pos += 1;
    write(&line[..pos]);
}

fn du_emit_postorder(
    nodes: &[DuNode],
    idx: usize,
    all_files: bool,
    human: bool,
    raw_bytes: bool,
    depth: usize,
) {
    if depth <= FIND_MAX_DEPTH && nodes[idx].is_dir {
        let target_parent = idx as u16;
        for child_idx in (idx + 1)..nodes.len() {
            if nodes[child_idx].parent == target_parent {
                du_emit_postorder(nodes, child_idx, all_files, human, raw_bytes, depth + 1);
            }
        }
    }
    if nodes[idx].is_dir || all_files || nodes[idx].parent == DU_NO_PARENT {
        du_emit_node(&nodes[idx], human, raw_bytes);
    }
}

pub fn du() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("du: usage: du [-s] [-h|-b|-k] [-a] [-j N] [path...]\n");
        return 1;
    };
    let opts = match parse_du_args(&argv[..argc]) {
        Ok(DuCmd::Help) => {
            putstr(DU_HELP);
            return 0;
        }
        Ok(DuCmd::Run(o)) => o,
        Err(DuArgErr::UnknownOption(ch)) => {
            putstr("du: unknown option -");
            if let Ok(s) = core::str::from_utf8(&[ch]) {
                putstr(s);
            }
            putstr("\n");
            return 1;
        }
        Err(DuArgErr::Usage) => {
            putstr("du: usage: du [-s] [-h|-b|-k] [-a] [-j N] [path...]\n");
            return 1;
        }
    };

    let mut vfs = Client::new();
    let mut root_indices = [0u16; ARGC_MAX];
    let mut root_count = 0usize;
    let mut had_err = false;
    let mut dir_roots = 0usize;

    {
        let mut st = DU_STATE.lock();
        st.reset(opts.all_files);
        for &p in &opts.paths[..opts.path_count] {
            match vfs.stat(p.as_bytes()) {
                Ok(meta) => {
                    let is_dir = meta.kind == 2;
                    let own = if is_dir { 0 } else { meta.size };
                    if let Some(id) = st.alloc_node(p.as_bytes(), is_dir, 0, DU_NO_PARENT, own) {
                        root_indices[root_count] = id;
                        root_count += 1;
                        if is_dir {
                            st.push_dir(id);
                            dir_roots += 1;
                        }
                    }
                }
                Err(code) => {
                    print_vfs_cmd_err("du", p, code, false);
                    had_err = true;
                }
            }
        }
    }

    if dir_roots > 0 {
        let workers = opts.jobs.min(MT_MAX_JOBS);
        let mut handles: [Option<JoinHandle>; MT_MAX_JOBS] = [const { None }; MT_MAX_JOBS];
        let mut spawned = 0usize;
        if workers > 1 {
            for slot in handles.iter_mut().take(workers - 1) {
                if let Ok(h) = thread::spawn(du_worker_loop) {
                    *slot = Some(h);
                    spawned += 1;
                }
            }
        }
        du_worker_loop();
        for slot in handles.iter_mut().take(spawned) {
            if let Some(h) = slot.take() {
                let _ = h.join();
            }
        }
    }

    let mut st = DU_STATE.lock();
    if st.had_err {
        had_err = true;
    }
    let total_nodes = st.node_count;
    for i in 0..total_nodes {
        st.nodes[i].total_bytes = st.nodes[i].own_bytes;
    }
    for i in (0..total_nodes).rev() {
        let p = st.nodes[i].parent as usize;
        if p < i {
            let child_sum = st.nodes[i].total_bytes;
            st.nodes[p].total_bytes = st.nodes[p].total_bytes.saturating_add(child_sum);
        }
    }

    for &r_id in &root_indices[..root_count] {
        let r = r_id as usize;
        if opts.summarize {
            du_emit_node(&st.nodes[r], opts.human, opts.raw_bytes);
        } else {
            du_emit_postorder(
                &st.nodes[..total_nodes],
                r,
                opts.all_files,
                opts.human,
                opts.raw_bytes,
                0,
            );
        }
    }

    if had_err {
        1
    } else {
        0
    }
}

// ============================================================================
// 2. /bin/lz4 —— pz4 风格多线程 8×8KiB 条带并行 LZ4 压缩/解压与 BLAKE3 帧校验
// ============================================================================

const LZ4_STRIPE_BLOCKS: usize = MT_MAX_JOBS; // 8 × 8 KiB = 64 KiB/条带

static mut LZ4_RAW_BUF: [[u8; LZ4_BLOCK_SIZE]; LZ4_STRIPE_BLOCKS] =
    [[0; LZ4_BLOCK_SIZE]; LZ4_STRIPE_BLOCKS];
static mut LZ4_COMP_BUF: [[u8; LZ4_BLOCK_SIZE]; LZ4_STRIPE_BLOCKS] =
    [[0; LZ4_BLOCK_SIZE]; LZ4_STRIPE_BLOCKS];
static mut LZ4_RAW_LENS: [usize; LZ4_STRIPE_BLOCKS] = [0; LZ4_STRIPE_BLOCKS];
static LZ4_STORED_WORDS: [AtomicU32; LZ4_STRIPE_BLOCKS] =
    [const { AtomicU32::new(0) }; LZ4_STRIPE_BLOCKS];
static LZ4_STRIPE_COUNT: AtomicUsize = AtomicUsize::new(0);
static LZ4_NEXT_BLK: AtomicUsize = AtomicUsize::new(0);
static LZ4_CODEC_ERR: AtomicBool = AtomicBool::new(false);

fn lz4_compress_worker() {
    let count = LZ4_STRIPE_COUNT.load(Ordering::Relaxed);
    let mut dict = [0u16; LZ4_HASH_SLOTS];
    loop {
        let idx = LZ4_NEXT_BLK.fetch_add(1, Ordering::Relaxed);
        if idx >= count {
            break;
        }
        // SAFETY: 每个 idx 由原子 fetch_add 唯一认领，各工作线程仅读写属于自身的
        // `LZ4_RAW_BUF[idx]` 与 `LZ4_COMP_BUF[idx]` 8KiB 槽位，零跨槽别名。
        unsafe {
            let raw_len = (&*(&raw const LZ4_RAW_LENS))[idx];
            let src = &(&*(&raw const LZ4_RAW_BUF))[idx][..raw_len];
            let dst_full = &mut (&mut *(&raw mut LZ4_COMP_BUF))[idx];
            let max_comp = raw_len.saturating_sub(1);
            let stored_word = if max_comp > 0 {
                match lz4_compress_block(src, &mut dst_full[..max_comp], &mut dict) {
                    Some(c_len) if c_len > 0 && c_len < raw_len => c_len as u32,
                    _ => {
                        dst_full[..raw_len].copy_from_slice(src);
                        (raw_len as u32) | LZ4_RAW_BLOCK_FLAG
                    }
                }
            } else {
                dst_full[..raw_len].copy_from_slice(src);
                (raw_len as u32) | LZ4_RAW_BLOCK_FLAG
            };
            LZ4_STORED_WORDS[idx].store(stored_word, Ordering::Release);
        }
    }
}

fn lz4_decompress_worker() {
    let count = LZ4_STRIPE_COUNT.load(Ordering::Relaxed);
    loop {
        let idx = LZ4_NEXT_BLK.fetch_add(1, Ordering::Relaxed);
        if idx >= count {
            break;
        }
        if LZ4_CODEC_ERR.load(Ordering::Relaxed) {
            break;
        }
        let word = LZ4_STORED_WORDS[idx].load(Ordering::Acquire);
        let is_raw = (word & LZ4_RAW_BLOCK_FLAG) != 0;
        let stored_len = (word & !LZ4_RAW_BLOCK_FLAG) as usize;
        // SAFETY: 同 `lz4_compress_worker`，每个 idx 槽由单一线程独占解压。
        unsafe {
            let raw_len = (&*(&raw const LZ4_RAW_LENS))[idx];
            let src = &(&*(&raw const LZ4_COMP_BUF))[idx][..stored_len];
            let dst = &mut (&mut *(&raw mut LZ4_RAW_BUF))[idx][..raw_len];
            if is_raw {
                if stored_len != raw_len {
                    LZ4_CODEC_ERR.store(true, Ordering::Relaxed);
                } else {
                    dst.copy_from_slice(src);
                }
            } else {
                match lz4_decompress_block(src, dst) {
                    Ok(dec_len) if dec_len == raw_len => {}
                    _ => LZ4_CODEC_ERR.store(true, Ordering::Relaxed),
                }
            }
        }
    }
}

fn lz4_run_stripe_workers(block_count: usize, jobs: usize, worker_fn: fn()) {
    LZ4_STRIPE_COUNT.store(block_count, Ordering::Relaxed);
    LZ4_NEXT_BLK.store(0, Ordering::Relaxed);
    let workers = jobs.min(MT_MAX_JOBS).min(block_count);
    let mut handles: [Option<JoinHandle>; MT_MAX_JOBS] = [const { None }; MT_MAX_JOBS];
    let mut spawned = 0usize;
    if workers > 1 {
        for slot in handles.iter_mut().take(workers - 1) {
            if let Ok(h) = thread::spawn_tagged(ISA_TAG_ACCEL, worker_fn) {
                *slot = Some(h);
                spawned += 1;
            }
        }
    }
    worker_fn();
    for slot in handles.iter_mut().take(spawned) {
        if let Some(h) = slot.take() {
            let _ = h.join();
        }
    }
}

enum ReadExactErr {
    CleanEof,
    Truncated,
    Vfs(u32),
}

fn read_exact_or_eof(vfs: &mut Client, fd: u32, out: &mut [u8]) -> Result<(), ReadExactErr> {
    let mut off = 0usize;
    while off < out.len() {
        match vfs.read_fd(fd, &mut out[off..]) {
            Ok((0, _)) => {
                return if off == 0 {
                    Err(ReadExactErr::CleanEof)
                } else {
                    Err(ReadExactErr::Truncated)
                };
            }
            Ok((n, _)) => off += n,
            Err(code) => return Err(ReadExactErr::Vfs(code)),
        }
    }
    Ok(())
}

fn lz4_emit_bytes(vfs: &mut Client, dst_fd: Option<u32>, dst_name: &str, data: &[u8]) -> Result<(), ()> {
    if let Some(fd) = dst_fd {
        if let Err(code) = vfs.write_all_fd(fd, data) {
            print_vfs_cmd_err("lz4", dst_name, code, true);
            return Err(());
        }
    } else {
        write(data);
    }
    Ok(())
}

fn lz4_compress_cmd(vfs: &mut Client, src: &str, dst: Option<&str>, force: bool, jobs: usize) -> u32 {
    if let Some(d) = dst {
        if d == src {
            putstr("lz4: source and destination paths must differ\n");
            return 1;
        }
        if !force && vfs.stat(d.as_bytes()).is_ok() {
            putstr("lz4: ");
            putstr(d);
            putstr(": file exists (use -f to overwrite)\n");
            return 1;
        }
    }

    match vfs.stat(src.as_bytes()) {
        Ok(st) if st.kind == 2 => {
            print_vfs_cmd_err("lz4", src, ERR_ISDIR, false);
            return 1;
        }
        Ok(_) => {}
        Err(code) => {
            print_vfs_cmd_err("lz4", src, code, false);
            return 1;
        }
    }

    let (src_fd, _) = match vfs.open(src.as_bytes(), VFS_OPEN_RDONLY) {
        Ok(v) => v,
        Err(code) => {
            print_vfs_cmd_err("lz4", src, code, false);
            return 1;
        }
    };

    let dst_fd = if let Some(d) = dst {
        match vfs.open(
            d.as_bytes(),
            VFS_OPEN_WRONLY | VFS_OPEN_CREAT | VFS_OPEN_TRUNC,
        ) {
            Ok((fd, _)) => Some(fd),
            Err(code) => {
                let _ = vfs.close(src_fd);
                print_vfs_cmd_err("lz4", d, code, true);
                return 1;
            }
        }
    } else {
        None
    };
    let dst_label = dst.unwrap_or("(stdout)");

    let mut hdr = [0u8; 12];
    hdr[0..8].copy_from_slice(&LZ4_FRAME_MAGIC);
    hdr[8..12].copy_from_slice(&(LZ4_BLOCK_SIZE as u32).to_le_bytes());
    if lz4_emit_bytes(vfs, dst_fd, dst_label, &hdr).is_err() {
        if let Some(fd) = dst_fd {
            let _ = vfs.close(fd);
        }
        let _ = vfs.close(src_fd);
        return 1;
    }

    let mut hasher = blake3::Hasher::new();
    let mut total_raw: u64 = 0;
    let mut eof = false;

    while !eof {
        let mut blk_count = 0usize;
        while blk_count < LZ4_STRIPE_BLOCKS {
            // SAFETY: 主线程在唤醒压缩工作线程前顺序填充 `LZ4_RAW_BUF[blk_count]`。
            let slot_buf = unsafe { &mut (&mut *(&raw mut LZ4_RAW_BUF))[blk_count] };
            let mut filled = 0usize;
            while filled < LZ4_BLOCK_SIZE {
                match vfs.read_fd(src_fd, &mut slot_buf[filled..]) {
                    Ok((0, _)) => {
                        eof = true;
                        break;
                    }
                    Ok((n, _)) => filled += n,
                    Err(code) => {
                        if let Some(fd) = dst_fd {
                            let _ = vfs.close(fd);
                        }
                        let _ = vfs.close(src_fd);
                        if let Some(d) = dst {
                            let _ = vfs.remove(d.as_bytes());
                        }
                        print_vfs_cmd_err("lz4", src, code, false);
                        return 1;
                    }
                }
            }
            if filled == 0 {
                break;
            }
            hasher.update(&slot_buf[..filled]);
            total_raw = total_raw.saturating_add(filled as u64);
            unsafe {
                (&mut *(&raw mut LZ4_RAW_LENS))[blk_count] = filled;
            }
            blk_count += 1;
            if eof {
                break;
            }
        }

        if blk_count == 0 {
            break;
        }

        lz4_run_stripe_workers(blk_count, jobs, lz4_compress_worker);

        for b in 0..blk_count {
            let raw_len = unsafe { (&*(&raw const LZ4_RAW_LENS))[b] as u32 };
            let stored_word = LZ4_STORED_WORDS[b].load(Ordering::Acquire);
            let stored_len = (stored_word & !LZ4_RAW_BLOCK_FLAG) as usize;
            let mut blk_hdr = [0u8; 8];
            blk_hdr[0..4].copy_from_slice(&raw_len.to_le_bytes());
            blk_hdr[4..8].copy_from_slice(&stored_word.to_le_bytes());
            let payload = unsafe { &(&*(&raw const LZ4_COMP_BUF))[b][..stored_len] };
            if lz4_emit_bytes(vfs, dst_fd, dst_label, &blk_hdr).is_err()
                || lz4_emit_bytes(vfs, dst_fd, dst_label, payload).is_err()
            {
                if let Some(fd) = dst_fd {
                    let _ = vfs.close(fd);
                }
                let _ = vfs.close(src_fd);
                return 1;
            }
        }
    }

    let mut trailer = [0u8; 44];
    trailer[0..4].copy_from_slice(&0u32.to_le_bytes());
    trailer[4..12].copy_from_slice(&total_raw.to_le_bytes());
    trailer[12..44].copy_from_slice(hasher.finalize().as_bytes());
    let write_ok = lz4_emit_bytes(vfs, dst_fd, dst_label, &trailer).is_ok();

    if let Some(fd) = dst_fd {
        let _ = vfs.close(fd);
    }
    let _ = vfs.close(src_fd);
    if write_ok {
        0
    } else {
        1
    }
}

fn lz4_abort_decompress(vfs: &mut Client, src_fd: u32, dst_fd: Option<u32>, dst_path: Option<&str>) {
    if let Some(fd) = dst_fd {
        let _ = vfs.close(fd);
    }
    let _ = vfs.close(src_fd);
    if let Some(d) = dst_path {
        let _ = vfs.remove(d.as_bytes());
    }
}

fn lz4_decompress_cmd(
    vfs: &mut Client,
    src: &str,
    dst: Option<&str>,
    test_only: bool,
    force: bool,
    jobs: usize,
) -> u32 {
    if !test_only {
        if let Some(d) = dst {
            if d == src {
                putstr("lz4: source and destination paths must differ\n");
                return 1;
            }
            if !force && vfs.stat(d.as_bytes()).is_ok() {
                putstr("lz4: ");
                putstr(d);
                putstr(": file exists (use -f to overwrite)\n");
                return 1;
            }
        }
    }

    let (src_fd, _) = match vfs.open(src.as_bytes(), VFS_OPEN_RDONLY) {
        Ok(v) => v,
        Err(code) => {
            print_vfs_cmd_err("lz4", src, code, false);
            return 1;
        }
    };

    let mut hdr = [0u8; 12];
    match read_exact_or_eof(vfs, src_fd, &mut hdr) {
        Ok(()) => {}
        Err(ReadExactErr::Vfs(code)) => {
            let _ = vfs.close(src_fd);
            print_vfs_cmd_err("lz4", src, code, false);
            return 1;
        }
        Err(_) => {
            let _ = vfs.close(src_fd);
            putstr("lz4: ");
            putstr(src);
            putstr(": invalid or truncated SOSLZ4v1 header\n");
            return 1;
        }
    }

    let block_cap = u32::from_le_bytes([hdr[8], hdr[9], hdr[10], hdr[11]]) as usize;
    if hdr[0..8] != LZ4_FRAME_MAGIC || !(1..=LZ4_BLOCK_SIZE).contains(&block_cap) {
        let _ = vfs.close(src_fd);
        putstr("lz4: ");
        putstr(src);
        putstr(": bad frame magic or unsupported block size\n");
        return 1;
    }

    let dst_fd = if !test_only {
        if let Some(d) = dst {
            match vfs.open(
                d.as_bytes(),
                VFS_OPEN_WRONLY | VFS_OPEN_CREAT | VFS_OPEN_TRUNC,
            ) {
                Ok((fd, _)) => Some(fd),
                Err(code) => {
                    let _ = vfs.close(src_fd);
                    print_vfs_cmd_err("lz4", d, code, true);
                    return 1;
                }
            }
        } else {
            None
        }
    } else {
        None
    };
    let dst_label = dst.unwrap_or("(stdout)");

    let mut hasher = blake3::Hasher::new();
    let mut total_raw: u64 = 0;
    let mut hit_eof_marker = false;

    while !hit_eof_marker {
        let mut blk_count = 0usize;
        while blk_count < LZ4_STRIPE_BLOCKS {
            let mut raw_len_bytes = [0u8; 4];
            match read_exact_or_eof(vfs, src_fd, &mut raw_len_bytes) {
                Ok(()) => {}
                Err(ReadExactErr::Vfs(code)) => {
                    lz4_abort_decompress(vfs, src_fd, dst_fd, dst);
                    print_vfs_cmd_err("lz4", src, code, false);
                    return 1;
                }
                Err(_) => {
                    lz4_abort_decompress(vfs, src_fd, dst_fd, dst);
                    putstr("lz4: ");
                    putstr(src);
                    putstr(": unexpected EOF before frame trailer\n");
                    return 1;
                }
            }
            let raw_len = u32::from_le_bytes(raw_len_bytes) as usize;
            if raw_len == 0 {
                hit_eof_marker = true;
                break;
            }
            if raw_len > block_cap {
                lz4_abort_decompress(vfs, src_fd, dst_fd, dst);
                putstr("lz4: ");
                putstr(src);
                putstr(": corrupted block header\n");
                return 1;
            }

            let mut word_bytes = [0u8; 4];
            if read_exact_or_eof(vfs, src_fd, &mut word_bytes).is_err() {
                lz4_abort_decompress(vfs, src_fd, dst_fd, dst);
                putstr("lz4: ");
                putstr(src);
                putstr(": truncated block descriptor\n");
                return 1;
            }
            let stored_word = u32::from_le_bytes(word_bytes);
            let is_raw = (stored_word & LZ4_RAW_BLOCK_FLAG) != 0;
            let stored_len = (stored_word & !LZ4_RAW_BLOCK_FLAG) as usize;
            if stored_len == 0
                || stored_len > block_cap
                || (is_raw && stored_len != raw_len)
                || (!is_raw && stored_len >= raw_len)
            {
                lz4_abort_decompress(vfs, src_fd, dst_fd, dst);
                putstr("lz4: ");
                putstr(src);
                putstr(": invalid compressed block length\n");
                return 1;
            }

            // SAFETY: 主线程在派生解压工作线程前顺序读入 `LZ4_COMP_BUF[blk_count]`。
            let comp_slot = unsafe { &mut (&mut *(&raw mut LZ4_COMP_BUF))[blk_count][..stored_len] };
            if read_exact_or_eof(vfs, src_fd, comp_slot).is_err() {
                lz4_abort_decompress(vfs, src_fd, dst_fd, dst);
                putstr("lz4: ");
                putstr(src);
                putstr(": truncated compressed block payload\n");
                return 1;
            }

            unsafe {
                (&mut *(&raw mut LZ4_RAW_LENS))[blk_count] = raw_len;
            }
            LZ4_STORED_WORDS[blk_count].store(stored_word, Ordering::Release);
            blk_count += 1;
        }

        if blk_count > 0 {
            LZ4_CODEC_ERR.store(false, Ordering::Relaxed);
            lz4_run_stripe_workers(blk_count, jobs, lz4_decompress_worker);
            if LZ4_CODEC_ERR.load(Ordering::Relaxed) {
                lz4_abort_decompress(vfs, src_fd, dst_fd, dst);
                putstr("lz4: ");
                putstr(src);
                putstr(": corrupted LZ4 block data\n");
                return 1;
            }

            for b in 0..blk_count {
                let raw_len = unsafe { (&*(&raw const LZ4_RAW_LENS))[b] };
                let raw_slice = unsafe { &(&*(&raw const LZ4_RAW_BUF))[b][..raw_len] };
                hasher.update(raw_slice);
                total_raw = total_raw.saturating_add(raw_len as u64);
                if !test_only && lz4_emit_bytes(vfs, dst_fd, dst_label, raw_slice).is_err() {
                    lz4_abort_decompress(vfs, src_fd, dst_fd, dst);
                    return 1;
                }
            }
        }
    }

    let mut tail = [0u8; 40];
    if read_exact_or_eof(vfs, src_fd, &mut tail).is_err() {
        lz4_abort_decompress(vfs, src_fd, dst_fd, dst);
        putstr("lz4: ");
        putstr(src);
        putstr(": truncated BLAKE3 frame trailer\n");
        return 1;
    }
    let expected_total = u64::from_le_bytes(tail[0..8].try_into().unwrap());
    let actual_hash = *hasher.finalize().as_bytes();
    if total_raw != expected_total || actual_hash != tail[8..40] {
        lz4_abort_decompress(vfs, src_fd, dst_fd, dst);
        putstr("lz4: ");
        putstr(src);
        putstr(": BLAKE3 integrity check FAILED\n");
        return 1;
    }

    if let Some(fd) = dst_fd {
        let _ = vfs.close(fd);
    }
    let _ = vfs.close(src_fd);

    if test_only {
        write(src.as_bytes());
        write(b": OK (");
        write_u64_stdout(total_raw);
        write(b" bytes verified)\n");
    }
    0
}

pub fn lz4() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("lz4: usage: lz4 [-d|-t] [-f] [-c] [-j N] <src> [dst]\n");
        return 1;
    };
    let opts = match parse_lz4_args(&argv[..argc]) {
        Ok(Lz4Cmd::Help) => {
            putstr(LZ4_HELP);
            return 0;
        }
        Ok(Lz4Cmd::Run(o)) => o,
        Err(Lz4ArgErr::UnknownOption(ch)) => {
            putstr("lz4: unknown option -");
            if let Ok(s) = core::str::from_utf8(&[ch]) {
                putstr(s);
            }
            putstr("\n");
            return 1;
        }
        Err(Lz4ArgErr::Usage) => {
            putstr("lz4: usage: lz4 [-d|-t] [-f] [-c] [-j N] <src> [dst]\n");
            return 1;
        }
    };

    let mut derived_buf = [0u8; SHELL_PATH_MAX];
    let dst_str: Option<&str> = if opts.test_only || opts.to_stdout {
        None
    } else if let Some(d) = opts.dst {
        Some(d)
    } else {
        let Some(dlen) =
            derive_lz4_dst_path(opts.src.as_bytes(), opts.decompress, &mut derived_buf)
        else {
            putstr("lz4: cannot derive output filename (specify <dst>)\n");
            return 1;
        };
        let Ok(s) = core::str::from_utf8(&derived_buf[..dlen]) else {
            putstr("lz4: invalid destination path\n");
            return 1;
        };
        Some(s)
    };

    let mut vfs = Client::new();
    if opts.decompress {
        lz4_decompress_cmd(
            &mut vfs,
            opts.src,
            dst_str,
            opts.test_only,
            opts.force,
            opts.jobs,
        )
    } else {
        lz4_compress_cmd(&mut vfs, opts.src, dst_str, opts.force, opts.jobs)
    }
}

// ============================================================================
// 3. /bin/stress —— 多线程异构 SMP / 弹性栈 / Futex REQUEUE / VFS 压测与演示
// ============================================================================

static STRESS_DEADLINE: AtomicU64 = AtomicU64::new(0);
static STRESS_PID_TAG: AtomicU32 = AtomicU32::new(0);
static STRESS_CPU_OPS: AtomicU64 = AtomicU64::new(0);
static STRESS_MEM_OPS: AtomicU64 = AtomicU64::new(0);
static STRESS_FUTEX_OPS: AtomicU64 = AtomicU64::new(0);
static STRESS_IO_OPS: AtomicU64 = AtomicU64::new(0);
static STRESS_ERRORS: AtomicU64 = AtomicU64::new(0);

static STRESS_MTX: FutexMutex<u64> = FutexMutex::new(0);
static STRESS_CV: FutexCondvar = FutexCondvar::new();

fn stress_cpu_worker(id: usize) {
    let deadline = STRESS_DEADLINE.load(Ordering::Acquire);
    let tls_cookie = 0x5354_5253_0000_0000u64 | (id as u64);
    thread::tls_set(tls_cookie);

    let mut state = 0x9E37_79B9_7F4A_7C15u64 ^ ((id as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9));
    let mut block = [0u8; 256];
    for (i, b) in block.iter_mut().enumerate() {
        *b = (i as u8).wrapping_mul(31).wrapping_add(id as u8);
    }
    let ref_digest = *blake3::hash(&block).as_bytes();

    let mut local_ops = 0u64;
    loop {
        for round in 0..4u64 {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            let mix = state.wrapping_mul(0x2545_F491_4F6C_DD1D);
            let digest = *blake3::hash(&block).as_bytes();
            if digest != ref_digest || thread::tls_get() != tls_cookie {
                STRESS_ERRORS.fetch_add(1, Ordering::Relaxed);
            }
            core::hint::black_box(mix ^ u64::from(digest[0]));
            let _ = round;
        }
        local_ops += 4;
        if monotonic_ticks() >= deadline {
            break;
        }
        if (local_ops & 15) == 0 {
            thread::yield_now();
        }
    }
    STRESS_CPU_OPS.fetch_add(local_ops, Ordering::Relaxed);
}

/// 递归触摸子线程 64 KiB 弹性栈（5 层 × 4 KiB = 20 KiB，真实触发 `service-mm` 按需物理栈页生长）。
#[inline(never)]
fn touch_elastic_stack_frames(depth: usize, seed: u64) -> Result<u64, ()> {
    let mut frame = [0u64; 512]; // 4096 B
    let head_val = seed.wrapping_add((depth as u64) * 0x1000_0003);
    let tail_val = head_val ^ 0xA5A5_5A5A_F0F0_0F0F;
    unsafe {
        core::ptr::write_volatile(&mut frame[0], head_val);
        core::ptr::write_volatile(&mut frame[255], head_val.rotate_left(17));
        core::ptr::write_volatile(&mut frame[511], tail_val);
    }
    let child_acc = if depth > 1 {
        touch_elastic_stack_frames(depth - 1, seed.rotate_left(7))?
    } else {
        0
    };
    let h = unsafe { core::ptr::read_volatile(&frame[0]) };
    let m = unsafe { core::ptr::read_volatile(&frame[255]) };
    let t = unsafe { core::ptr::read_volatile(&frame[511]) };
    if h != head_val || m != head_val.rotate_left(17) || t != tail_val {
        return Err(());
    }
    Ok(child_acc ^ h ^ t)
}

fn stress_mem_worker(id: usize) {
    let deadline = STRESS_DEADLINE.load(Ordering::Acquire);
    let mut round = (id as u64 + 1) * 0x1234_5678;
    let mut local_ops = 0u64;
    loop {
        match touch_elastic_stack_frames(5, round) {
            Ok(sig) => {
                core::hint::black_box(sig);
                local_ops += 1;
            }
            Err(()) => {
                STRESS_ERRORS.fetch_add(1, Ordering::Relaxed);
            }
        }
        round = round.wrapping_add(0x9E37_79B9);
        if monotonic_ticks() >= deadline {
            break;
        }
        thread::yield_now();
    }
    STRESS_MEM_OPS.fetch_add(local_ops, Ordering::Relaxed);
}

fn stress_futex_worker(id: usize) {
    let deadline = STRESS_DEADLINE.load(Ordering::Acquire);
    let mut local_ops = 0u64;
    let mut step = id as u64;
    loop {
        let now = monotonic_ticks();
        if now >= deadline {
            break;
        }
        {
            let mut g = STRESS_MTX.lock();
            *g = g.wrapping_add(1);
            if (step & 1) == 0 {
                drop(g);
                STRESS_CV.notify_all_on(&STRESS_MTX);
            } else if now + 25_000 < deadline {
                let (_g2, _) = STRESS_CV.wait_timeout_ticks(g, 15_000);
            }
        }
        step = step.wrapping_add(1);
        local_ops += 1;
        if (local_ops & 7) == 0 {
            thread::yield_now();
        }
    }
    STRESS_CV.notify_all_on(&STRESS_MTX);
    STRESS_FUTEX_OPS.fetch_add(local_ops, Ordering::Relaxed);
}

fn format_stress_tmp_path(pid: u32, slot: usize, out: &mut [u8; 48]) -> usize {
    const PREFIX: &[u8] = b"/tmp/.stress-";
    out[..PREFIX.len()].copy_from_slice(PREFIX);
    let mut pos = PREFIX.len();
    let mut dbuf = [0u8; 20];
    let pd = format_u64_dec(u64::from(pid), &mut dbuf);
    out[pos..pos + pd.len()].copy_from_slice(pd);
    pos += pd.len();
    out[pos] = b'-';
    pos += 1;
    let sd = format_u64_dec(slot as u64, &mut dbuf);
    out[pos..pos + sd.len()].copy_from_slice(sd);
    pos += sd.len();
    pos
}

fn stress_io_worker(slot: usize) {
    let deadline = STRESS_DEADLINE.load(Ordering::Acquire);
    let pid = STRESS_PID_TAG.load(Ordering::Relaxed);
    let mut path_buf = [0u8; 48];
    let plen = format_stress_tmp_path(pid, slot, &mut path_buf);
    let path = &path_buf[..plen];

    let mut vfs = Client::new();
    let mut wbuf = [0u8; 512];
    let mut rbuf = [0u8; 512];
    let mut round = 0u64;
    let mut local_ops = 0u64;

    loop {
        for (i, b) in wbuf.iter_mut().enumerate() {
            *b = ((i as u64)
                .wrapping_mul(17)
                .wrapping_add(round)
                .wrapping_add(slot as u64 * 53)) as u8;
        }
        let ok = vfs.write(path, &wbuf).is_ok_and(|n| n == wbuf.len())
            && vfs
                .read(path, &mut rbuf)
                .is_ok_and(|n| n == wbuf.len() && rbuf == wbuf)
            && vfs.remove(path).is_ok();
        if ok {
            local_ops += 1;
        } else {
            let _ = vfs.remove(path);
            STRESS_ERRORS.fetch_add(1, Ordering::Relaxed);
        }
        round = round.wrapping_add(1);
        if monotonic_ticks() >= deadline {
            break;
        }
        thread::yield_now();
    }
    STRESS_IO_OPS.fetch_add(local_ops, Ordering::Relaxed);
}

pub fn stress() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let Some(argc) = collect_args(&mut argv) else {
        putstr("stress: usage: stress [-c N] [-m N] [-f N] [-i N] [-t ms] [-s]\n");
        return 1;
    };
    let opts = match parse_stress_args(&argv[..argc]) {
        Ok(StressCmd::Help) => {
            putstr(STRESS_HELP);
            return 0;
        }
        Ok(StressCmd::Run(o)) => o,
        Err(StressArgErr::UnknownOption) | Err(StressArgErr::Usage) => {
            putstr("stress: usage: stress [-c N] [-m N] [-f N] [-i N] [-t ms] [-s]\n");
            return 1;
        }
    };

    let pid_tag = ((syscall::thread_self_packed() >> 24) & 0xFF) as u32;
    let start_ticks = monotonic_ticks();
    let deadline = start_ticks.saturating_add(u64::from(opts.duration_ms) * 10_000);

    STRESS_PID_TAG.store(pid_tag, Ordering::Relaxed);
    STRESS_DEADLINE.store(deadline, Ordering::Release);
    STRESS_CPU_OPS.store(0, Ordering::Relaxed);
    STRESS_MEM_OPS.store(0, Ordering::Relaxed);
    STRESS_FUTEX_OPS.store(0, Ordering::Relaxed);
    STRESS_IO_OPS.store(0, Ordering::Relaxed);
    STRESS_ERRORS.store(0, Ordering::Relaxed);
    *STRESS_MTX.lock() = 0;

    if !opts.short {
        write(b"stress: spawning ");
        write_u64_stdout(opts.total_threads() as u64);
        write(b" threads (cpu=");
        write_u64_stdout(opts.cpu_threads as u64);
        write(b" mem=");
        write_u64_stdout(opts.mem_threads as u64);
        write(b" futex=");
        write_u64_stdout(opts.futex_threads as u64);
        write(b" io=");
        write_u64_stdout(opts.io_threads as u64);
        write(b") for ");
        write_u64_stdout(u64::from(opts.duration_ms));
        write(b"ms\n");
    }

    let mut handles: [Option<JoinHandle>; STRESS_MAX_THREADS] = [const { None }; STRESS_MAX_THREADS];
    let mut spawned = 0usize;

    for i in 0..opts.cpu_threads {
        match thread::spawn_tagged(ISA_TAG_RV64V, move || stress_cpu_worker(i)) {
            Ok(h) => {
                handles[spawned] = Some(h);
                spawned += 1;
            }
            Err(_) => {
                STRESS_ERRORS.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    for i in 0..opts.mem_threads {
        match thread::spawn_tagged(ISA_TAG_ACCEL, move || stress_mem_worker(i)) {
            Ok(h) => {
                handles[spawned] = Some(h);
                spawned += 1;
            }
            Err(_) => {
                STRESS_ERRORS.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    for i in 0..opts.futex_threads {
        match thread::spawn_tagged(ISA_TAG_RV64GC, move || stress_futex_worker(i)) {
            Ok(h) => {
                handles[spawned] = Some(h);
                spawned += 1;
            }
            Err(_) => {
                STRESS_ERRORS.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    for i in 0..opts.io_threads {
        match thread::spawn_tagged(ISA_TAG_RV64GC, move || stress_io_worker(i)) {
            Ok(h) => {
                handles[spawned] = Some(h);
                spawned += 1;
            }
            Err(_) => {
                STRESS_ERRORS.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    while monotonic_ticks() < deadline {
        let rem = deadline.saturating_sub(monotonic_ticks());
        yield_wait(rem.min(50_000));
        STRESS_CV.notify_all_on(&STRESS_MTX);
    }
    STRESS_CV.notify_all_on(&STRESS_MTX);

    for slot in handles.iter_mut().take(spawned) {
        if let Some(h) = slot.take() {
            if !matches!(h.join(), Ok(0)) {
                STRESS_ERRORS.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    let elapsed_ms = (monotonic_ticks().saturating_sub(start_ticks) / 10_000).max(1);
    let cpu_ops = STRESS_CPU_OPS.load(Ordering::Relaxed);
    let mem_ops = STRESS_MEM_OPS.load(Ordering::Relaxed);
    let futex_ops = STRESS_FUTEX_OPS.load(Ordering::Relaxed);
    let io_ops = STRESS_IO_OPS.load(Ordering::Relaxed);
    let errs = STRESS_ERRORS.load(Ordering::Relaxed);

    write(b"stress: done in ");
    write_u64_stdout(elapsed_ms);
    write(b"ms - cpu=");
    write_u64_stdout(cpu_ops);
    write(b" mem=");
    write_u64_stdout(mem_ops);
    write(b" futex=");
    write_u64_stdout(futex_ops);
    write(b" io=");
    write_u64_stdout(io_ops);
    write(b" errors=");
    write_u64_stdout(errs);
    write(b"\n");

    if errs == 0 {
        0
    } else {
        1
    }
}
