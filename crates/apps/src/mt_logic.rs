//! 多线程 Linux 实用工具（`grep` / `blake3sum` / `sort` / `du` / `lz4` / `stress`）
//! 纯 `no_std` 零堆核心逻辑层：命令行解析、帮助菜单、并行归并排序、BLAKE3 清单解析、
//! 人类可读磁盘容量格式化及零分配标准 LZ4 块编解码器（宿主机与 RISC-V 目标机双端共用）。

use core::cmp::Ordering;

use crate::cmd::{parse_pos_u32, ARGC_MAX, SHELL_PATH_MAX};

/// 多线程工具在 4 核 SMP 下的默认并行工作线程数。
pub const MT_DEFAULT_JOBS: usize = 4;
/// 单进程并行工作线程上限（低于 `MAX_THREADS_PER_PROC = 16`，预留充足线程槽余量）。
pub const MT_MAX_JOBS: usize = 8;
/// `/bin/stress` 单次允许派生的异构工作线程总数上限。
pub const STRESS_MAX_THREADS: usize = 12;

/// 解析 `-j <1..=8>` 并行线程数。
pub fn parse_jobs_val(s: &str) -> Option<usize> {
    let n = parse_pos_u32(s)? as usize;
    (1..=MT_MAX_JOBS).contains(&n).then_some(n)
}

/// 解析非负小整数（`0..=max`，供 `stress -c/-m/-f/-i` 使用）。
fn parse_bounded_usize(s: &str, max: usize) -> Option<usize> {
    if s == "0" {
        return Some(0);
    }
    let n = parse_pos_u32(s)? as usize;
    (n <= max).then_some(n)
}

// ============================================================================
// 1. /bin/grep —— 多线程递归目录与多文件文本检索
// ============================================================================

/// `/bin/grep` 80 列帮助菜单（首行与既有 UX-R1 契约严格一致，每行 <= 78 列）。
pub const GREP_HELP: &str = "\
grep - Search lines matching a literal substring

Usage: grep [-r|-R] [-n] [-c] [-i] [-l] [-j <1..8>] [-e] <pattern> [path...]

Options:
  -r | -R                Recursively search directories in parallel
  -n                     Prefix each matching line with 1-based line number
  -c                     Print only a count of matching lines per input
  -i                     Ignore ASCII case distinctions in pattern & input
  -l                     Print only names of files with matching lines
  -j <1..8>              Worker thread count for multi-file search (def: 4)
  -e <pattern>           Explicitly specify pattern (useful if leading '-')
  -h | --help            Show this help message

Examples:
  grep \"hello world\" /tmp/note.txt
  grep -rn -i -j 4 error /data
";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GrepOpts<'a> {
    pub pattern: &'a str,
    pub recursive: bool,
    pub line_number: bool,
    pub count_only: bool,
    pub ignore_case: bool,
    pub files_with_matches: bool,
    pub jobs: usize,
    pub paths: [&'a str; ARGC_MAX],
    pub path_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrepCmd<'a> {
    Help,
    Run(GrepOpts<'a>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrepArgErr {
    UnknownOption(u8),
    Usage,
}

pub fn parse_grep_args<'a>(args: &[&'a str]) -> Result<GrepCmd<'a>, GrepArgErr> {
    if args.len() == 1 && matches!(args[0], "-h" | "--help") {
        return Ok(GrepCmd::Help);
    }
    let mut recursive = false;
    let mut line_number = false;
    let mut count_only = false;
    let mut ignore_case = false;
    let mut files_with_matches = false;
    let mut jobs = MT_DEFAULT_JOBS;
    let mut pattern: Option<&'a str> = None;
    let mut paths = [""; ARGC_MAX];
    let mut path_count = 0usize;
    let mut options = true;
    let mut i = 0usize;

    while i < args.len() {
        let a = args[i];
        if options && a == "--" {
            options = false;
            i += 1;
            continue;
        }
        if options && a == "--help" {
            return Ok(GrepCmd::Help);
        }
        if options && a.starts_with('-') && a.len() > 1 {
            if a == "-j" {
                let val = args.get(i + 1).ok_or(GrepArgErr::Usage)?;
                jobs = parse_jobs_val(val).ok_or(GrepArgErr::Usage)?;
                i += 2;
                continue;
            }
            if a == "-e" {
                let pat = args.get(i + 1).copied().ok_or(GrepArgErr::Usage)?;
                if pat.is_empty() {
                    return Err(GrepArgErr::Usage);
                }
                pattern = Some(pat);
                i += 2;
                continue;
            }
            if a.starts_with("--") {
                return Err(GrepArgErr::Usage);
            }
            for &ch in &a.as_bytes()[1..] {
                match ch {
                    b'r' | b'R' => recursive = true,
                    b'n' => line_number = true,
                    b'c' => count_only = true,
                    b'i' => ignore_case = true,
                    b'l' => files_with_matches = true,
                    b'h' if args.len() == 1 => return Ok(GrepCmd::Help),
                    other => return Err(GrepArgErr::UnknownOption(other)),
                }
            }
            i += 1;
            continue;
        }
        if pattern.is_none() {
            if a.is_empty() {
                return Err(GrepArgErr::Usage);
            }
            pattern = Some(a);
        } else {
            if a.is_empty() || path_count >= ARGC_MAX {
                return Err(GrepArgErr::Usage);
            }
            paths[path_count] = a;
            path_count += 1;
        }
        i += 1;
    }

    let Some(pat) = pattern else {
        return Err(GrepArgErr::Usage);
    };
    Ok(GrepCmd::Run(GrepOpts {
        pattern: pat,
        recursive,
        line_number,
        count_only,
        ignore_case,
        files_with_matches,
        jobs,
        paths,
        path_count,
    }))
}

/// 判断单行字节切片是否包含字面模式 `pat`（支持大小写敏感与 ASCII 忽略大小写）。
pub fn grep_line_matches(line: &[u8], pat: &[u8], ignore_case: bool) -> bool {
    let clean = line.strip_suffix(b"\r").unwrap_or(line);
    if pat.is_empty() {
        return true;
    }
    if clean.len() < pat.len() {
        return false;
    }
    if !ignore_case {
        clean.windows(pat.len()).any(|w| w == pat)
    } else {
        clean
            .windows(pat.len())
            .any(|w| w.eq_ignore_ascii_case(pat))
    }
}

// ============================================================================
// 2. /bin/blake3sum —— 多线程保序并行哈希与清单校验 (-c)
// ============================================================================

/// `/bin/blake3sum` 80 列帮助菜单（每行 <= 78 列）。
pub const BLAKE3SUM_HELP: &str = "\
blake3sum - Compute or verify BLAKE3 cryptographic digests in parallel

Usage: blake3sum [-r] [-c] [-j <1..8>] [path...]

Options:
  -r                     Recursively hash all files under directories
  -c | --check           Read BLAKE3 sums from [path...] and verify files
  -j <1..8>              RV64V-tagged worker thread count (default: 4)
  -h | --help            Show this help message

Examples:
  blake3sum /mnt/disk/README.TXT
  blake3sum -r -j 4 /data > /tmp/sums.b3 && blake3sum -c -j 4 /tmp/sums.b3
";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blake3Opts<'a> {
    pub recursive: bool,
    pub check: bool,
    pub jobs: usize,
    pub paths: [&'a str; ARGC_MAX],
    pub path_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blake3Cmd<'a> {
    Help,
    Run(Blake3Opts<'a>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blake3ArgErr {
    UnknownOption(u8),
    Usage,
}

pub fn parse_blake3_args<'a>(args: &[&'a str]) -> Result<Blake3Cmd<'a>, Blake3ArgErr> {
    if args.len() == 1 && matches!(args[0], "-h" | "--help") {
        return Ok(Blake3Cmd::Help);
    }
    let mut recursive = false;
    let mut check = false;
    let mut jobs = MT_DEFAULT_JOBS;
    let mut paths = [""; ARGC_MAX];
    let mut path_count = 0usize;
    let mut options = true;
    let mut i = 0usize;

    while i < args.len() {
        let a = args[i];
        if options && a == "--" {
            options = false;
            i += 1;
            continue;
        }
        if options && a == "--help" {
            return Ok(Blake3Cmd::Help);
        }
        if options && a == "--check" {
            check = true;
            i += 1;
            continue;
        }
        if options && a.starts_with('-') && a.len() > 1 {
            if a == "-j" {
                let val = args.get(i + 1).ok_or(Blake3ArgErr::Usage)?;
                jobs = parse_jobs_val(val).ok_or(Blake3ArgErr::Usage)?;
                i += 2;
                continue;
            }
            if a.starts_with("--") {
                return Err(Blake3ArgErr::Usage);
            }
            for &ch in &a.as_bytes()[1..] {
                match ch {
                    b'r' => recursive = true,
                    b'c' => check = true,
                    other => return Err(Blake3ArgErr::UnknownOption(other)),
                }
            }
            i += 1;
            continue;
        }
        if a.is_empty() || path_count >= ARGC_MAX {
            return Err(Blake3ArgErr::Usage);
        }
        paths[path_count] = a;
        path_count += 1;
        i += 1;
    }

    if recursive && check {
        return Err(Blake3ArgErr::Usage);
    }
    Ok(Blake3Cmd::Run(Blake3Opts {
        recursive,
        check,
        jobs,
        paths,
        path_count,
    }))
}

#[inline]
fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// 解析 64 字节十六进制 BLAKE3 摘要字符串为 32 字节数组。
pub fn parse_hex_32(hex: &[u8]) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        let hi = hex_nibble(hex[i * 2])?;
        let lo = hex_nibble(hex[i * 2 + 1])?;
        *slot = (hi << 4) | lo;
    }
    Some(out)
}

/// 解析 `blake3sum -c` 清单单行（`<64-hex>  <path>` 或 `<64-hex> *<path>`）。
/// 空行与 `#` 注释行返回 `Ok(None)`，格式非法返回 `Err(())`。
pub fn parse_blake3_manifest_line(line: &[u8]) -> Result<Option<([u8; 32], &[u8])>, ()> {
    let clean = line.strip_suffix(b"\r").unwrap_or(line);
    let trimmed = clean.trim_ascii_start();
    if trimmed.is_empty() || trimmed.starts_with(b"#") {
        return Ok(None);
    }
    if clean.len() < 67 {
        return Err(());
    }
    let digest = parse_hex_32(&clean[..64]).ok_or(())?;
    if clean[64] != b' ' || !matches!(clean[65], b' ' | b'*') {
        return Err(());
    }
    let path = &clean[66..];
    if path.is_empty() || path.len() > SHELL_PATH_MAX {
        return Err(());
    }
    Ok(Some((digest, path)))
}

// ============================================================================
// 3. /bin/sort —— 多线程分块并行归并排序 (-r / -n / -u / -j)
// ============================================================================

/// `/bin/sort` 80 列帮助菜单（每行 <= 78 列）。
pub const SORT_HELP: &str = "\
sort - Sort, deduplicate, or merge text lines in parallel

Usage: sort [-r] [-n] [-u] [-j <1..8>] [file]

Options:
  -r                     Reverse the result of comparisons
  -n                     Compare according to leading signed numeric value
  -u                     Output only unique lines (deduplicate equal lines)
  -j <1..8>              Parallel merge-sort worker threads (default: 4)
  -h | --help            Show this help message

Examples:
  sort /tmp/list.txt | uniq
  sort -n -r -u -j 4 /tmp/scores.txt
";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SortOpts<'a> {
    pub reverse: bool,
    pub numeric: bool,
    pub unique: bool,
    pub jobs: usize,
    pub path: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortCmd<'a> {
    Help,
    Run(SortOpts<'a>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortArgErr {
    UnknownOption(u8),
    Usage,
}

pub fn parse_sort_args<'a>(args: &[&'a str]) -> Result<SortCmd<'a>, SortArgErr> {
    if args.len() == 1 && matches!(args[0], "-h" | "--help") {
        return Ok(SortCmd::Help);
    }
    let mut reverse = false;
    let mut numeric = false;
    let mut unique = false;
    let mut jobs = MT_DEFAULT_JOBS;
    let mut path: Option<&'a str> = None;
    let mut options = true;
    let mut i = 0usize;

    while i < args.len() {
        let a = args[i];
        if options && a == "--" {
            options = false;
            i += 1;
            continue;
        }
        if options && a == "--help" {
            return Ok(SortCmd::Help);
        }
        if options && a.starts_with('-') && a.len() > 1 {
            if a == "-j" {
                let val = args.get(i + 1).ok_or(SortArgErr::Usage)?;
                jobs = parse_jobs_val(val).ok_or(SortArgErr::Usage)?;
                i += 2;
                continue;
            }
            if a.starts_with("--") {
                return Err(SortArgErr::Usage);
            }
            for &ch in &a.as_bytes()[1..] {
                match ch {
                    b'r' => reverse = true,
                    b'n' => numeric = true,
                    b'u' => unique = true,
                    other => return Err(SortArgErr::UnknownOption(other)),
                }
            }
            i += 1;
            continue;
        }
        if a.is_empty() || path.is_some() {
            return Err(SortArgErr::Usage);
        }
        path = Some(if a == "-" { "" } else { a });
        i += 1;
    }

    let norm_path = match path {
        Some("") => None,
        other => other,
    };
    Ok(SortCmd::Run(SortOpts {
        reverse,
        numeric,
        unique,
        jobs,
        path: norm_path,
    }))
}

/// 解析行首可选空白后的有符号十进制整数（GNU `sort -n` 语义：无数字前缀计为 `0`，溢出饱和）。
pub fn parse_leading_i64(line: &[u8]) -> i64 {
    let mut i = 0usize;
    while i < line.len() && matches!(line[i], b' ' | b'\t') {
        i += 1;
    }
    if i >= line.len() {
        return 0;
    }
    let mut neg = false;
    if line[i] == b'-' {
        neg = true;
        i += 1;
    } else if line[i] == b'+' {
        i += 1;
    }
    if i >= line.len() || !line[i].is_ascii_digit() {
        return 0;
    }
    let mut acc: u64 = 0;
    while i < line.len() && line[i].is_ascii_digit() {
        acc = acc
            .saturating_mul(10)
            .saturating_add(u64::from(line[i] - b'0'));
        i += 1;
    }
    if neg {
        if acc >= 0x8000_0000_0000_0000 {
            i64::MIN
        } else {
            -(acc as i64)
        }
    } else if acc > i64::MAX as u64 {
        i64::MAX
    } else {
        acc as i64
    }
}

/// 比较两行文本（支持 `-n` 数值序 + 字典序决胜，以及 `-r` 逆序）。
#[inline]
pub fn compare_sort_lines(a: &[u8], b: &[u8], numeric: bool, reverse: bool) -> Ordering {
    let ord = if numeric {
        let na = parse_leading_i64(a);
        let nb = parse_leading_i64(b);
        na.cmp(&nb).then_with(|| a.cmp(b))
    } else {
        a.cmp(b)
    };
    if reverse {
        ord.reverse()
    } else {
        ord
    }
}

/// 切分字节缓冲中的全部行区间 `(start, end)`（不含 `'\n'`，紧凑 `u32` 下标）。
pub fn line_spans_u32(data: &[u8], out: &mut [(u32, u32)]) -> usize {
    if data.is_empty() || out.is_empty() {
        return 0;
    }
    let mut n = 0usize;
    let mut s = 0usize;
    for (i, &b) in data.iter().enumerate() {
        if b == b'\n' {
            if n < out.len() {
                out[n] = (s as u32, i as u32);
                n += 1;
            }
            s = i + 1;
        }
    }
    if s < data.len() && n < out.len() {
        out[n] = (s as u32, data.len() as u32);
        n += 1;
    }
    n
}

/// 将两个相邻有序下标区间 `left` 与 `right` 稳定归并到 `dst`。
pub fn merge_sorted_runs(
    data: &[u8],
    spans: &[(u32, u32)],
    left: &[u16],
    right: &[u16],
    dst: &mut [u16],
    numeric: bool,
    reverse: bool,
) {
    let mut li = 0usize;
    let mut ri = 0usize;
    let mut di = 0usize;
    while li < left.len() && ri < right.len() {
        let la = spans[left[li] as usize];
        let rb = spans[right[ri] as usize];
        let a_slice = &data[la.0 as usize..la.1 as usize];
        let b_slice = &data[rb.0 as usize..rb.1 as usize];
        if compare_sort_lines(a_slice, b_slice, numeric, reverse) != Ordering::Greater {
            dst[di] = left[li];
            li += 1;
        } else {
            dst[di] = right[ri];
            ri += 1;
        }
        di += 1;
    }
    if li < left.len() {
        let rem = left.len() - li;
        dst[di..di + rem].copy_from_slice(&left[li..]);
    } else if ri < right.len() {
        let rem = right.len() - ri;
        dst[di..di + rem].copy_from_slice(&right[ri..]);
    }
}

/// 单分块稳定自底向上归并排序（`O(N log N)`，零递归，仅使用切片内局部暂存）。
pub fn sort_chunk_indices(
    data: &[u8],
    spans: &[(u32, u32)],
    indices: &mut [u16],
    scratch: &mut [u16],
    numeric: bool,
    reverse: bool,
) {
    let n = indices.len();
    if n <= 1 {
        return;
    }
    let mut width = 1usize;
    while width < n {
        let mut start = 0usize;
        while start < n {
            let mid = (start + width).min(n);
            let end = (start + width * 2).min(n);
            if mid < end {
                merge_sorted_runs(
                    data,
                    spans,
                    &indices[start..mid],
                    &indices[mid..end],
                    &mut scratch[start..end],
                    numeric,
                    reverse,
                );
            } else {
                scratch[start..end].copy_from_slice(&indices[start..end]);
            }
            start = end;
        }
        indices.copy_from_slice(&scratch[..n]);
        width *= 2;
    }
}

/// 对已排序的下标序列原地去重（`-u` 语义：相等比较键仅保留首条，与 GNU `sort -u` / `sort -nu` 对齐）。
pub fn dedup_sorted_indices(
    data: &[u8],
    spans: &[(u32, u32)],
    order: &mut [u16],
    numeric: bool,
) -> usize {
    if order.is_empty() {
        return 0;
    }
    let mut write_idx = 1usize;
    for read_idx in 1..order.len() {
        let prev = spans[order[write_idx - 1] as usize];
        let curr = spans[order[read_idx] as usize];
        let a = &data[prev.0 as usize..prev.1 as usize];
        let b = &data[curr.0 as usize..curr.1 as usize];
        let equal = if numeric {
            parse_leading_i64(a) == parse_leading_i64(b) && a == b
        } else {
            a == b
        };
        if !equal {
            order[write_idx] = order[read_idx];
            write_idx += 1;
        }
    }
    write_idx
}

// ============================================================================
// 4. /bin/du —— 多线程共享工作队列并行磁盘空间分析
// ============================================================================

/// `/bin/du` 80 列帮助菜单（注意 `-h` 为人类可读单位，`--help` 为帮助，每行 <= 78 列）。
pub const DU_HELP: &str = "\
du - Estimate file and directory space usage in parallel

Usage: du [-s] [-h|-b|-k] [-a] [-j <1..8>] [path...]

Options:
  -s                     Display only a total summary for each argument
  -h                     Print sizes in human-readable format (B, K, M)
  -b                     Print exact apparent byte counts instead of KiB
  -k                     Print 1024-byte KiB block counts (default)
  -a                     Write counts for all files, not just directories
  -j <1..8>              Parallel directory-walk worker threads (default: 4)
  --help                 Show this help message

Examples:
  du -sh /data
  du -h -a -j 4 /tmp
";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DuOpts<'a> {
    pub summarize: bool,
    pub human: bool,
    pub raw_bytes: bool,
    pub all_files: bool,
    pub jobs: usize,
    pub paths: [&'a str; ARGC_MAX],
    pub path_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DuCmd<'a> {
    Help,
    Run(DuOpts<'a>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DuArgErr {
    UnknownOption(u8),
    Usage,
}

pub fn parse_du_args<'a>(args: &[&'a str]) -> Result<DuCmd<'a>, DuArgErr> {
    if args.len() == 1 && args[0] == "--help" {
        return Ok(DuCmd::Help);
    }
    let mut summarize = false;
    let mut human = false;
    let mut raw_bytes = false;
    let mut all_files = false;
    let mut jobs = MT_DEFAULT_JOBS;
    let mut paths = [""; ARGC_MAX];
    let mut path_count = 0usize;
    let mut options = true;
    let mut i = 0usize;

    while i < args.len() {
        let a = args[i];
        if options && a == "--" {
            options = false;
            i += 1;
            continue;
        }
        if options && a == "--help" {
            return Ok(DuCmd::Help);
        }
        if options && a.starts_with('-') && a.len() > 1 {
            if a == "-j" {
                let val = args.get(i + 1).ok_or(DuArgErr::Usage)?;
                jobs = parse_jobs_val(val).ok_or(DuArgErr::Usage)?;
                i += 2;
                continue;
            }
            if a.starts_with("--") {
                return Err(DuArgErr::Usage);
            }
            for &ch in &a.as_bytes()[1..] {
                match ch {
                    b's' => summarize = true,
                    b'h' => {
                        human = true;
                        raw_bytes = false;
                    }
                    b'b' => {
                        raw_bytes = true;
                        human = false;
                    }
                    b'k' => {
                        human = false;
                        raw_bytes = false;
                    }
                    b'a' => all_files = true,
                    other => return Err(DuArgErr::UnknownOption(other)),
                }
            }
            i += 1;
            continue;
        }
        if a.is_empty() || path_count >= ARGC_MAX {
            return Err(DuArgErr::Usage);
        }
        paths[path_count] = a;
        path_count += 1;
        i += 1;
    }

    if summarize && all_files {
        return Err(DuArgErr::Usage);
    }
    if path_count == 0 {
        paths[0] = "/";
        path_count = 1;
    }
    Ok(DuCmd::Run(DuOpts {
        summarize,
        human,
        raw_bytes,
        all_files,
        jobs,
        paths,
        path_count,
    }))
}

fn write_u64_to(mut v: u64, out: &mut [u8]) -> usize {
    let mut tmp = [0u8; 20];
    let mut idx = tmp.len();
    loop {
        idx -= 1;
        tmp[idx] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    let digits = &tmp[idx..];
    out[..digits.len()].copy_from_slice(digits);
    digits.len()
}

/// 格式化 `du` 容量列（默认 1024-byte KiB 向上取整、`-b` 精确字节、`-h` 人类可读 `B`/`K`/`M`）。
pub fn format_du_size(bytes: u64, human: bool, raw_bytes: bool, out: &mut [u8; 24]) -> &[u8] {
    if raw_bytes {
        let n = write_u64_to(bytes, out);
        return &out[..n];
    }
    if !human {
        let kib = bytes.div_ceil(1024);
        let n = write_u64_to(kib, out);
        return &out[..n];
    }
    if bytes < 1024 {
        let mut n = write_u64_to(bytes, out);
        out[n] = b'B';
        n += 1;
        return &out[..n];
    }
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * 1024;
    let (unit_val, suffix) = if bytes < MIB {
        (KIB, b'K')
    } else {
        (MIB, b'M')
    };
    if bytes < 10 * unit_val {
        let tenths = (bytes.saturating_mul(10) + unit_val - 1) / unit_val;
        let whole = tenths / 10;
        let frac = tenths % 10;
        let mut n = write_u64_to(whole, out);
        out[n] = b'.';
        out[n + 1] = b'0' + (frac as u8);
        out[n + 2] = suffix;
        n += 3;
        &out[..n]
    } else {
        let whole = bytes.div_ceil(unit_val);
        let mut n = write_u64_to(whole, out);
        out[n] = suffix;
        n += 1;
        &out[..n]
    }
}

// ============================================================================
// 5. /bin/lz4 —— 多线程分块并行 LZ4 压缩/解压与 BLAKE3 帧校验
// ============================================================================

/// `/bin/lz4` 80 列帮助菜单（每行 <= 78 列）。
pub const LZ4_HELP: &str = "\
lz4 - Multi-threaded block LZ4 compressor and decompressor

Usage: lz4 [-d] [-t] [-f] [-c] [-j <1..8>] <src> [dst]

Options:
  -d                     Decompress <src> (default: compress)
  -t                     Test compressed frame & BLAKE3 integrity only
  -f                     Overwrite existing destination file
  -c                     Write output to standard output
  -j <1..8>              ACCEL-tagged parallel codec threads (default: 4)
  -h | --help            Show this help message

Examples:
  lz4 -j 4 /mnt/disk/input.bin /tmp/input.lz4
  lz4 -t -j 4 /tmp/input.lz4 && lz4 -d -f -j 4 /tmp/input.lz4 /tmp/out.bin
";

/// ScriptOS 多块并行 LZ4 帧魔数（12B 帧头：`SOSLZ4v1` + `block_size: u32 LE`）。
pub const LZ4_FRAME_MAGIC: [u8; 8] = *b"SOSLZ4v1";
/// 默认并行独立压缩分块字节数（8 KiB）。
pub const LZ4_BLOCK_SIZE: usize = 8192;
/// 分块存储长度最高位标志：不可压缩块按原始未压缩字节直存。
pub const LZ4_RAW_BLOCK_FLAG: u32 = 0x8000_0000;
/// LZ4 块字典哈希表槽位数（2048 × `u16` = 4 KiB，置于各工作线程私有弹性栈）。
pub const LZ4_HASH_SLOTS: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lz4Opts<'a> {
    pub decompress: bool,
    pub test_only: bool,
    pub force: bool,
    pub to_stdout: bool,
    pub jobs: usize,
    pub src: &'a str,
    pub dst: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lz4Cmd<'a> {
    Help,
    Run(Lz4Opts<'a>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lz4ArgErr {
    UnknownOption(u8),
    Usage,
}

pub fn parse_lz4_args<'a>(args: &[&'a str]) -> Result<Lz4Cmd<'a>, Lz4ArgErr> {
    if args.len() == 1 && matches!(args[0], "-h" | "--help") {
        return Ok(Lz4Cmd::Help);
    }
    let mut decompress = false;
    let mut test_only = false;
    let mut force = false;
    let mut to_stdout = false;
    let mut jobs = MT_DEFAULT_JOBS;
    let mut pos: [&'a str; 2] = [""; 2];
    let mut pos_count = 0usize;
    let mut options = true;
    let mut i = 0usize;

    while i < args.len() {
        let a = args[i];
        if options && a == "--" {
            options = false;
            i += 1;
            continue;
        }
        if options && a == "--help" {
            return Ok(Lz4Cmd::Help);
        }
        if options && a.starts_with('-') && a.len() > 1 {
            if a == "-j" {
                let val = args.get(i + 1).ok_or(Lz4ArgErr::Usage)?;
                jobs = parse_jobs_val(val).ok_or(Lz4ArgErr::Usage)?;
                i += 2;
                continue;
            }
            if a.starts_with("--") {
                return Err(Lz4ArgErr::Usage);
            }
            for &ch in &a.as_bytes()[1..] {
                match ch {
                    b'd' => decompress = true,
                    b't' => {
                        test_only = true;
                        decompress = true;
                    }
                    b'f' => force = true,
                    b'c' => to_stdout = true,
                    other => return Err(Lz4ArgErr::UnknownOption(other)),
                }
            }
            i += 1;
            continue;
        }
        if a.is_empty() || pos_count >= 2 {
            return Err(Lz4ArgErr::Usage);
        }
        pos[pos_count] = a;
        pos_count += 1;
        i += 1;
    }

    if pos_count == 0 {
        return Err(Lz4ArgErr::Usage);
    }
    if (test_only || to_stdout) && pos_count > 1 {
        return Err(Lz4ArgErr::Usage);
    }
    Ok(Lz4Cmd::Run(Lz4Opts {
        decompress,
        test_only,
        force,
        to_stdout,
        jobs,
        src: pos[0],
        dst: (pos_count == 2).then_some(pos[1]),
    }))
}

/// 当未显式传入 `[dst]` 时推导默认目标路径：压缩追加 `.lz4`，解压剥离 `.lz4` 后缀。
pub fn derive_lz4_dst_path(
    src: &[u8],
    decompress: bool,
    out: &mut [u8; SHELL_PATH_MAX],
) -> Option<usize> {
    if src.is_empty() {
        return None;
    }
    if decompress {
        let stripped = src.strip_suffix(b".lz4")?;
        if stripped.is_empty() || stripped.len() > out.len() {
            return None;
        }
        out[..stripped.len()].copy_from_slice(stripped);
        Some(stripped.len())
    } else {
        let total = src.len().checked_add(4)?;
        if total > out.len() {
            return None;
        }
        out[..src.len()].copy_from_slice(src);
        out[src.len()..total].copy_from_slice(b".lz4");
        Some(total)
    }
}

#[inline]
fn lz4_hash4(v: u32) -> usize {
    ((v.wrapping_mul(2_654_435_761)) >> 21) as usize
}

#[inline]
fn read_u32_at(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn emit_lz4_ext_len(mut rem: usize, dst: &mut [u8], out_pos: &mut usize) -> Option<()> {
    while rem >= 255 {
        *dst.get_mut(*out_pos)? = 255;
        *out_pos += 1;
        rem -= 255;
    }
    *dst.get_mut(*out_pos)? = rem as u8;
    *out_pos += 1;
    Some(())
}

/// 零堆标准 LZ4 原始块压缩器（输出严格小于 `dst.len()` 时返回 `Some(compressed_len)`；
/// 若不可压缩或超出 `dst` 容量则返回 `None`，由调用方回退为 `LZ4_RAW_BLOCK_FLAG` 未压缩直存）。
pub fn lz4_compress_block(
    src: &[u8],
    dst: &mut [u8],
    dict: &mut [u16; LZ4_HASH_SLOTS],
) -> Option<usize> {
    if src.is_empty() {
        return Some(0);
    }
    if src.len() > u16::MAX as usize {
        return None;
    }
    dict.fill(0);

    let mut anchor = 0usize;
    let mut ip = 0usize;
    let mut op = 0usize;
    // LZ4 规范：块尾至少保留 5 字节字面量，最后 12 字节内不启动新匹配扫描。
    let mflimit = src.len().saturating_sub(12);
    let match_limit = src.len().saturating_sub(5);

    if src.len() >= 13 {
        while ip <= mflimit {
            let seq = read_u32_at(src, ip);
            let h = lz4_hash4(seq);
            let ref_pos = dict[h] as usize;
            dict[h] = ip as u16;

            let offset = ip.saturating_sub(ref_pos);
            if offset == 0 || offset > 0xFFFF || read_u32_at(src, ref_pos) != seq {
                ip += 1 + ((ip - anchor) >> 5);
                continue;
            }

            let lit_len = ip - anchor;
            let mut match_len = 4usize;
            while ip + match_len < match_limit && src[ref_pos + match_len] == src[ip + match_len] {
                match_len += 1;
            }

            let token_pos = op;
            *dst.get_mut(op)? = 0;
            op += 1;

            let lit_tok = if lit_len >= 15 {
                emit_lz4_ext_len(lit_len - 15, dst, &mut op)?;
                15u8
            } else {
                lit_len as u8
            };
            if op + lit_len + 2 > dst.len() {
                return None;
            }
            dst[op..op + lit_len].copy_from_slice(&src[anchor..ip]);
            op += lit_len;

            dst[op] = (offset & 0xFF) as u8;
            dst[op + 1] = ((offset >> 8) & 0xFF) as u8;
            op += 2;

            let ml_minus_4 = match_len - 4;
            let ml_tok = if ml_minus_4 >= 15 {
                emit_lz4_ext_len(ml_minus_4 - 15, dst, &mut op)?;
                15u8
            } else {
                ml_minus_4 as u8
            };
            dst[token_pos] = (lit_tok << 4) | ml_tok;

            ip += match_len;
            anchor = ip;
            if ip <= mflimit {
                dict[lz4_hash4(read_u32_at(src, ip - 2))] = (ip - 2) as u16;
            }
        }
    }

    // 发射尾部剩余全部字面量序列（无后随 offset）。
    let last_lit = src.len() - anchor;
    let token_pos = op;
    *dst.get_mut(op)? = 0;
    op += 1;
    let lit_tok = if last_lit >= 15 {
        emit_lz4_ext_len(last_lit - 15, dst, &mut op)?;
        15u8
    } else {
        last_lit as u8
    };
    dst[token_pos] = lit_tok << 4;
    if op + last_lit > dst.len() {
        return None;
    }
    dst[op..op + last_lit].copy_from_slice(&src[anchor..]);
    op += last_lit;
    Some(op)
}

/// 零堆标准 LZ4 原始块解压器（严格边界检查，兼容重叠 RLE 回溯复制，畸形流返回 `Err(())`）。
pub fn lz4_decompress_block(src: &[u8], dst: &mut [u8]) -> Result<usize, ()> {
    if src.is_empty() {
        return Ok(0);
    }
    let mut ip = 0usize;
    let mut op = 0usize;

    while ip < src.len() {
        let token = src[ip];
        ip += 1;

        let mut lit_len = (token >> 4) as usize;
        if lit_len == 15 {
            loop {
                let extra = *src.get(ip).ok_or(())? as usize;
                ip += 1;
                lit_len = lit_len.checked_add(extra).ok_or(())?;
                if extra != 255 {
                    break;
                }
            }
        }

        let lit_end = ip.checked_add(lit_len).ok_or(())?;
        let out_lit_end = op.checked_add(lit_len).ok_or(())?;
        if lit_end > src.len() || out_lit_end > dst.len() {
            return Err(());
        }
        dst[op..out_lit_end].copy_from_slice(&src[ip..lit_end]);
        ip = lit_end;
        op = out_lit_end;

        if ip == src.len() {
            break;
        }
        if ip + 2 > src.len() {
            return Err(());
        }
        let offset = u16::from_le_bytes([src[ip], src[ip + 1]]) as usize;
        ip += 2;
        if offset == 0 || offset > op {
            return Err(());
        }

        let mut match_len = ((token & 0x0F) as usize) + 4;
        if (token & 0x0F) == 15 {
            loop {
                let extra = *src.get(ip).ok_or(())? as usize;
                ip += 1;
                match_len = match_len.checked_add(extra).ok_or(())?;
                if extra != 255 {
                    break;
                }
            }
        }

        let out_match_end = op.checked_add(match_len).ok_or(())?;
        if out_match_end > dst.len() {
            return Err(());
        }
        let match_src = op - offset;
        if offset >= match_len {
            dst.copy_within(match_src..match_src + match_len, op);
            op = out_match_end;
        } else {
            for k in 0..match_len {
                dst[op + k] = dst[match_src + k];
            }
            op = out_match_end;
        }
    }

    Ok(op)
}

// ============================================================================
// 6. /bin/stress —— 多线程异构 SMP / 弹性栈 / Futex / VFS 压测与实时演示
// ============================================================================

/// `/bin/stress` 80 列帮助菜单（每行 <= 78 列）。
pub const STRESS_HELP: &str = "\
stress - Multi-threaded SMP, memory, Futex & VFS workload generator

Usage: stress [-c <N>] [-m <N>] [-f <N>] [-i <N>] [-t <ms>] [-s]

Options:
  -c <0..8>              RV64V-tagged CPU/BLAKE3 compute threads (def: 2)
  -m <0..8>              ACCEL-tagged 20KiB elastic-stack threads (def: 1)
  -f <0..8>              Futex WAIT/WAKE/REQUEUE contention threads (def: 2)
  -i <0..4>              Concurrent /tmp VFS write/verify threads (def: 1)
  -t <10..60000>         Run duration in milliseconds (default: 400)
  -s                     Compact single-line metrics output
  -h | --help            Show this help message

Examples:
  stress -t 300
  stress -c 2 -m 1 -f 2 -i 1 -t 4000 &
";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StressOpts {
    pub cpu_threads: usize,
    pub mem_threads: usize,
    pub futex_threads: usize,
    pub io_threads: usize,
    pub duration_ms: u32,
    pub short: bool,
}

impl StressOpts {
    #[inline]
    pub const fn total_threads(&self) -> usize {
        self.cpu_threads + self.mem_threads + self.futex_threads + self.io_threads
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StressCmd {
    Help,
    Run(StressOpts),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StressArgErr {
    UnknownOption,
    Usage,
}

pub fn parse_stress_args(args: &[&str]) -> Result<StressCmd, StressArgErr> {
    if args.len() == 1 && matches!(args[0], "-h" | "--help" | "help") {
        return Ok(StressCmd::Help);
    }
    let mut cpu: Option<usize> = None;
    let mut mem: Option<usize> = None;
    let mut futex: Option<usize> = None;
    let mut io: Option<usize> = None;
    let mut duration_ms: u32 = 400;
    let mut short = false;
    let mut i = 0usize;

    while i < args.len() {
        match args[i] {
            "-h" | "--help" => return Ok(StressCmd::Help),
            "-s" | "--short" => {
                short = true;
                i += 1;
            }
            "-c" => {
                let v = args.get(i + 1).ok_or(StressArgErr::Usage)?;
                cpu = Some(parse_bounded_usize(v, MT_MAX_JOBS).ok_or(StressArgErr::Usage)?);
                i += 2;
            }
            "-m" => {
                let v = args.get(i + 1).ok_or(StressArgErr::Usage)?;
                mem = Some(parse_bounded_usize(v, MT_MAX_JOBS).ok_or(StressArgErr::Usage)?);
                i += 2;
            }
            "-f" => {
                let v = args.get(i + 1).ok_or(StressArgErr::Usage)?;
                futex = Some(parse_bounded_usize(v, MT_MAX_JOBS).ok_or(StressArgErr::Usage)?);
                i += 2;
            }
            "-i" => {
                let v = args.get(i + 1).ok_or(StressArgErr::Usage)?;
                io = Some(parse_bounded_usize(v, 4).ok_or(StressArgErr::Usage)?);
                i += 2;
            }
            "-t" => {
                let v = args.get(i + 1).ok_or(StressArgErr::Usage)?;
                let ms = parse_pos_u32(v).ok_or(StressArgErr::Usage)?;
                if !(10..=60_000).contains(&ms) {
                    return Err(StressArgErr::Usage);
                }
                duration_ms = ms;
                i += 2;
            }
            _ => return Err(StressArgErr::UnknownOption),
        }
    }

    let explicit = cpu.is_some() || mem.is_some() || futex.is_some() || io.is_some();
    let opts = if explicit {
        StressOpts {
            cpu_threads: cpu.unwrap_or(0),
            mem_threads: mem.unwrap_or(0),
            futex_threads: futex.unwrap_or(0),
            io_threads: io.unwrap_or(0),
            duration_ms,
            short,
        }
    } else {
        StressOpts {
            cpu_threads: 2,
            mem_threads: 1,
            futex_threads: 2,
            io_threads: 1,
            duration_ms,
            short,
        }
    };

    let total = opts.total_threads();
    if total == 0 || total > STRESS_MAX_THREADS {
        return Err(StressArgErr::Usage);
    }
    Ok(StressCmd::Run(opts))
}
