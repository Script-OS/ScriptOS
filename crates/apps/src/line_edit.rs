//! apps-shell 行编辑（Ctrl+A/E、方向键、Bracketed Paste / 复合 CSI 过滤、CRLF 折叠、Tab 补全）。纯逻辑，host 可测。

use sos_services::bin_protocol::BIN_APPS;

/// 交互式单行与脚本单行最大容量（512 字节，含留白，支撑长参数命令粘贴）。
pub const LINE_CAP: usize = 512;

/// 有限命令候选数由现有 BIN_APPS 与 builtin owner 派生。
pub const COMMAND_COUNT: usize = BIN_APPS.len() + crate::cmd::BUILTINS.len();

fn command_at(index: usize) -> Option<&'static [u8]> {
    if index < BIN_APPS.len() {
        Some(BIN_APPS[index].name.as_bytes())
    } else {
        crate::cmd::BUILTINS
            .get(index - BIN_APPS.len())
            .map(|(name, _)| *name)
    }
}

/// 从注册应用和 builtin dispatch 的唯一来源筛选命令候选。
pub fn filter_commands<'a>(prefix: &[u8], out: &mut [&'a [u8]]) -> usize {
    let mut count = 0;
    for index in 0..COMMAND_COUNT {
        let Some(name) = command_at(index) else {
            continue;
        };
        if name.starts_with(prefix) && count < out.len() {
            out[count] = name;
            count += 1;
        }
    }
    count
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(u8),
    Enter,
    Backspace,
    Delete,
    Left,
    Right,
    Home,
    End,
    KillEnd,
    KillToStart,
    KillWord,
    Clear,
    Tab,
    Interrupt,
    Up,
    Down,
    Ignore,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Esc {
    Idle,
    Esc,
    Ss3,
    Csi,
    /// 单一十进制参数累计（饱和上限 `9999`，用于识别 `\x1b[1~`..`\x1b[8~` 并完整吸收 `\x1b[200~`/`\x1b[201~`）。
    CsiParam(u16),
    /// 含分号、私有前缀（`?`/`>`）或中间字节的复合 CSI 序列：持续吞入 `0x20..=0x3F` 直至终结字节 `0x40..=0x7E`。
    CsiIgnore,
}

/// 折叠串口粘贴流中的 `CRLF`（`\r\n`）：当前字节紧随 `\r` 之后且为 `\n` 时返回 `true`（调用方跳过该冗余 `\n`），
/// 同时保持单独 `\r` 或单独 `\n` 均正常触发一次回车。
#[inline]
pub fn collapse_crlf(prev_was_cr: &mut bool, b: u8) -> bool {
    let skip = *prev_was_cr && b == b'\n';
    *prev_was_cr = b == b'\r';
    skip
}

/// 一字节解码。方向键/Delete/Bracketed Paste（`\x1b[200~`..`\x1b[201~`）跨多次 getchar，状态跨 NoData 保持。
pub fn decode(esc: &mut Esc, b: u8) -> Option<Key> {
    if !matches!(*esc, Esc::Idle) {
        if b == 0x03 {
            *esc = Esc::Idle;
            return Some(Key::Interrupt);
        }
        if b == 0x1b {
            *esc = Esc::Esc;
            return None;
        }
    }
    match (*esc, b) {
        (Esc::Idle, b'\r' | b'\n') => Some(Key::Enter),
        (Esc::Idle, 0x7f | 0x08) => Some(Key::Backspace),
        (Esc::Idle, 0x01) => Some(Key::Home),
        (Esc::Idle, 0x05) => Some(Key::End),
        (Esc::Idle, 0x02) => Some(Key::Left),
        (Esc::Idle, 0x06) => Some(Key::Right),
        (Esc::Idle, 0x04) => Some(Key::Delete),
        (Esc::Idle, 0x0b) => Some(Key::KillEnd),
        (Esc::Idle, 0x15) => Some(Key::KillToStart),
        (Esc::Idle, 0x17) => Some(Key::KillWord),
        (Esc::Idle, 0x0c) => Some(Key::Clear),
        (Esc::Idle, 0x09) => Some(Key::Tab),
        (Esc::Idle, 0x03) => Some(Key::Interrupt),
        (Esc::Idle, 0x10) => Some(Key::Up),
        (Esc::Idle, 0x0e) => Some(Key::Down),
        (Esc::Idle, 0x1b) => {
            *esc = Esc::Esc;
            None
        }
        (Esc::Idle, c) if (0x20..0x7f).contains(&c) => Some(Key::Char(c)),
        (Esc::Idle, _) => Some(Key::Ignore),
        (Esc::Esc, b'[') => {
            *esc = Esc::Csi;
            None
        }
        (Esc::Esc, b'O') => {
            *esc = Esc::Ss3;
            None
        }
        (Esc::Esc, _) => {
            *esc = Esc::Idle;
            Some(Key::Ignore)
        }
        (Esc::Ss3, b'A') => {
            *esc = Esc::Idle;
            Some(Key::Up)
        }
        (Esc::Ss3, b'B') => {
            *esc = Esc::Idle;
            Some(Key::Down)
        }
        (Esc::Ss3, b'C') => {
            *esc = Esc::Idle;
            Some(Key::Right)
        }
        (Esc::Ss3, b'D') => {
            *esc = Esc::Idle;
            Some(Key::Left)
        }
        (Esc::Ss3, b'H') => {
            *esc = Esc::Idle;
            Some(Key::Home)
        }
        (Esc::Ss3, b'F') => {
            *esc = Esc::Idle;
            Some(Key::End)
        }
        (Esc::Ss3, _) => {
            *esc = Esc::Idle;
            Some(Key::Ignore)
        }
        (Esc::Csi, b'C') => {
            *esc = Esc::Idle;
            Some(Key::Right)
        }
        (Esc::Csi, b'D') => {
            *esc = Esc::Idle;
            Some(Key::Left)
        }
        (Esc::Csi, b'H') => {
            *esc = Esc::Idle;
            Some(Key::Home)
        }
        (Esc::Csi, b'F') => {
            *esc = Esc::Idle;
            Some(Key::End)
        }
        (Esc::Csi, b'A') => {
            *esc = Esc::Idle;
            Some(Key::Up)
        }
        (Esc::Csi, b'B') => {
            *esc = Esc::Idle;
            Some(Key::Down)
        }
        (Esc::Csi, d) if d.is_ascii_digit() => {
            *esc = Esc::CsiParam((d - b'0') as u16);
            None
        }
        (Esc::Csi, c) if (0x20..=0x3f).contains(&c) => {
            *esc = Esc::CsiIgnore;
            None
        }
        (Esc::Csi, _) => {
            *esc = Esc::Idle;
            Some(Key::Ignore)
        }
        (Esc::CsiParam(n), d) if d.is_ascii_digit() => {
            *esc = Esc::CsiParam(
                n.saturating_mul(10)
                    .saturating_add((d - b'0') as u16)
                    .min(9999),
            );
            None
        }
        (Esc::CsiParam(_), c) if (0x20..=0x3f).contains(&c) => {
            *esc = Esc::CsiIgnore;
            None
        }
        (Esc::CsiParam(1 | 7), b'~') => {
            *esc = Esc::Idle;
            Some(Key::Home)
        }
        (Esc::CsiParam(3), b'~') => {
            *esc = Esc::Idle;
            Some(Key::Delete)
        }
        (Esc::CsiParam(4 | 8), b'~') => {
            *esc = Esc::Idle;
            Some(Key::End)
        }
        (Esc::CsiParam(_), _) => {
            *esc = Esc::Idle;
            Some(Key::Ignore)
        }
        (Esc::CsiIgnore, c) if (0x20..=0x3f).contains(&c) => None,
        (Esc::CsiIgnore, _) => {
            *esc = Esc::Idle;
            Some(Key::Ignore)
        }
    }
}

pub fn insert(buf: &mut [u8], len: &mut usize, cur: &mut usize, c: u8) -> bool {
    if *len >= buf.len() || *cur > *len {
        return false;
    }
    if *cur < *len {
        buf.copy_within(*cur..*len, *cur + 1);
    }
    buf[*cur] = c;
    *cur += 1;
    *len += 1;
    true
}

pub fn backspace(buf: &mut [u8], len: &mut usize, cur: &mut usize) -> bool {
    if *cur == 0 || *cur > *len {
        return false;
    }
    buf.copy_within(*cur..*len, *cur - 1);
    *cur -= 1;
    *len -= 1;
    true
}

pub fn delete(buf: &mut [u8], len: &mut usize, cur: &mut usize) -> bool {
    if *cur >= *len {
        return false;
    }
    buf.copy_within(*cur + 1..*len, *cur);
    *len -= 1;
    true
}

pub fn left(cur: &mut usize) -> bool {
    if *cur == 0 {
        return false;
    }
    *cur -= 1;
    true
}

pub fn right(len: usize, cur: &mut usize) -> bool {
    if *cur >= len {
        return false;
    }
    *cur += 1;
    true
}

pub fn home(cur: &mut usize) {
    *cur = 0;
}

pub fn end(len: usize, cur: &mut usize) {
    *cur = len;
}

pub fn kill_end(len: &mut usize, cur: usize) {
    if cur < *len {
        *len = cur;
    }
}

pub fn kill_to_start(buf: &mut [u8], len: &mut usize, cur: &mut usize) {
    if *cur == 0 || *cur > *len {
        return;
    }
    buf.copy_within(*cur..*len, 0);
    *len -= *cur;
    *cur = 0;
}

pub fn kill_word(buf: &mut [u8], len: &mut usize, cur: &mut usize) {
    if *cur == 0 || *cur > *len {
        return;
    }
    let mut i = *cur;
    while i > 0 && matches!(buf[i - 1], b' ' | b'\t') {
        i -= 1;
    }
    while i > 0 && !matches!(buf[i - 1], b' ' | b'\t') {
        i -= 1;
    }
    buf.copy_within(*cur..*len, i);
    *len -= *cur - i;
    *cur = i;
}

/// 光标处 token：`[start, end)`，end 取空格或行尾（不含光标后的半截也算进 token）。
pub fn token_span(buf: &[u8], len: usize, cur: usize) -> (usize, usize) {
    let c = cur.min(len);
    let mut s = c;
    while s > 0 && buf[s - 1] != b' ' {
        s -= 1;
    }
    let mut e = c;
    while e < len && buf[e] != b' ' {
        e += 1;
    }
    (s, e)
}

/// 第一 token（其前只有空格）→ 命令补全。
pub fn is_command_token(buf: &[u8], start: usize) -> bool {
    buf[..start].iter().all(|&b| b == b' ')
}

/// 若当前光标 token 是第 1 个参数（即紧随行首唯一命令词之后，其间仅有空格），
/// 返回行首命令词切片；否则返回 `None`。
pub fn subcommand_owner(buf: &[u8], start: usize) -> Option<&[u8]> {
    let prefix = &buf[..start.min(buf.len())];
    let mut i = 0usize;
    while i < prefix.len() && prefix[i] == b' ' {
        i += 1;
    }
    if i >= prefix.len() {
        return None;
    }
    let w0_start = i;
    while i < prefix.len() && prefix[i] != b' ' {
        i += 1;
    }
    let w0_end = i;
    if w0_end == prefix.len() {
        return None;
    }
    if prefix[w0_end..].iter().all(|&b| b == b' ') {
        Some(&prefix[w0_start..w0_end])
    } else {
        None
    }
}

/// 返回多子命令/选项工具的真实 Token 1 候选表（未注册命令返回空切片）。
pub fn subcommands_for(cmd: &[u8]) -> &'static [&'static [u8]] {
    match cmd {
        b"ws" => &[
            b"list",
            b"create",
            b"rename",
            b"switch",
            b"status",
            b"logs",
            b"restart",
            b"destroy",
            b"attention",
            b"freeze",
            b"thaw",
            b"daemon",
            b"quota",
            b"grow",
            b"shrink",
            b"send",
            b"recv",
            b"chan",
        ],
        b"lore" => &[
            b"status", b"commit", b"discard", b"gc", b"branches", b"checkout", b"merge", b"log",
            b"init", b"fork", b"handoff", b"trash", b"sync", b"archive", b"shadow",
        ],
        b"caps" => &[
            b"grant-safe",
            b"revoke-safe",
            b"grant-pkg-safe",
            b"revoke-pkg-safe",
            b"template",
            b"system",
            b"check-handle",
            b"check-commit",
            b"supervise-fault",
            b"probe-stack-grow",
            b"probe-stack-overflow",
            b"probe-mmio",
            b"probe-ramdisk",
            b"probe-pkg-cache",
        ],
        b"pkg" => &[b"list", b"apply", b"export"],
        b"ps" => &[b"ipc", b"stats", b"maps", b"-i", b"-s", b"-m"],
        b"free" => &[b"-c", b"--commit", b"--help"],
        b"top" => &[b"-b", b"--batch", b"-n", b"-d", b"--help"],
        b"dmesg" => &[b"-c", b"--clear", b"--help"],
        b"lsdev" => &[b"-v", b"--verbose", b"--help"],
        b"uname" => &[b"-a", b"-s", b"-r", b"-m", b"--help"],
        b"env" => &[
            b"status", b"base", b"get", b"set", b"unset", b"commit", b"-i", b"-u", b"--help",
        ],
        b"ifconfig" => &[
            b"status", b"up", b"down", b"inet", b"gw", b"dns", b"chan", b"arp", b"--help",
        ],
        b"dns" => &[b"cache", b"flush", b"server", b"--help"],
        b"netstat" => &[b"-a", b"--all", b"-i", b"--help"],
        b"ping" => &[b"-c", b"-W", b"-s", b"--help"],
        b"curl" => &[b"-s", b"-i", b"-I", b"-f", b"-m", b"-o", b"--help"],
        b"shell" => &[b"-c", b"-i", b"--help"],
        b"shutdown" => &[b"now", b"--help"],
        b"fastfetch" => &[
            b"-a",
            b"--all",
            b"-l",
            b"--logo",
            b"-c",
            b"--color",
            b"-p",
            b"--pipe",
            b"--no-color",
            b"--help",
        ],
        _ => &[],
    }
}

/// 按前缀筛选指定命令的 Token 1 子命令/选项候选，返回写入数量。
pub fn filter_subcommands<'a>(cmd: &[u8], prefix: &[u8], out: &mut [&'a [u8]]) -> usize {
    let mut count = 0usize;
    for &sub in subcommands_for(cmd) {
        if sub.starts_with(prefix) && count < out.len() {
            out[count] = sub;
            count += 1;
        }
    }
    count
}

/// 解析 VFS `CMD_LS` 换行分隔输出，按 `prefix` 筛选条目至 `out_buf`/`out_lens`。
/// `include_dirs == false` 时跳过目录项（用于裸命令位置收集 `/pkg` 可执行文件）。
pub fn parse_ls_candidates<const W: usize>(
    ls_out: &[u8],
    prefix: &[u8],
    include_dirs: bool,
    out_buf: &mut [[u8; W]],
    out_lens: &mut [usize],
    unique_dir: &mut bool,
) -> usize {
    let cap = out_buf.len().min(out_lens.len());
    let mut n = 0usize;
    let mut i = 0usize;
    *unique_dir = false;
    while i < ls_out.len() && n < cap {
        let s = i;
        while i < ls_out.len() && ls_out[i] != b'\n' {
            i += 1;
        }
        let mut ent = &ls_out[s..i];
        if i < ls_out.len() && ls_out[i] == b'\n' {
            i += 1;
        }
        if ent.is_empty() {
            continue;
        }
        let is_dir = ent.last() == Some(&b'/');
        if is_dir {
            if !include_dirs {
                continue;
            }
            ent = &ent[..ent.len() - 1];
        }
        if ent.is_empty() || !ent.starts_with(prefix) || ent.len() >= W {
            continue;
        }
        out_buf[n][..ent.len()].copy_from_slice(ent);
        out_lens[n] = ent.len();
        *unique_dir = n == 0 && is_dir;
        n += 1;
    }
    if n != 1 {
        *unique_dir = false;
    }
    n
}

/// 将 `extra` 中的候选去重追加到 `base[..base_count]`，返回合并后的总数量。
pub fn merge_unique_candidates<'a>(
    base: &mut [&'a [u8]],
    mut base_count: usize,
    extra: &[&'a [u8]],
) -> usize {
    for &cand in extra {
        if base_count >= base.len() {
            break;
        }
        if !base[..base_count].contains(&cand) {
            base[base_count] = cand;
            base_count += 1;
        }
    }
    base_count
}

/// 匹配项的公共前缀长度。
pub fn common_prefix_len(cands: &[&[u8]]) -> usize {
    if cands.is_empty() {
        return 0;
    }
    let mut n = cands[0].len();
    for c in &cands[1..] {
        let mut i = 0usize;
        while i < n && i < c.len() && c[i] == cands[0][i] {
            i += 1;
        }
        n = i;
    }
    n
}

/// 把 token 换成 `new_tok`；光标落到新 token 末。
pub fn replace_token(
    buf: &mut [u8],
    len: &mut usize,
    cur: &mut usize,
    start: usize,
    end: usize,
    new_tok: &[u8],
) -> bool {
    if start > end || end > *len {
        return false;
    }
    let old = end - start;
    let new = new_tok.len();
    if *len - old + new > buf.len() {
        return false;
    }
    // 把 token 之后的尾部搬到 `start + new`（new == old 时与源区间相同 =
    // no-op）。原实现两分支逐字相同，收敛为一处；此拷贝不可删——new !=
    // old 时它承担尾部搬移，否则 copy_from_slice 会破坏缓冲内容。
    buf.copy_within(end..*len, start + new);
    buf[start..start + new].copy_from_slice(new_tok);
    *len = *len - old + new;
    *cur = start + new;
    true
}

/// 路径 token 拆成 (dir, name)。相对路径 dir 为空，由调用方拼 cwd。
pub fn split_path_token(tok: &[u8]) -> (&[u8], &[u8]) {
    match tok.iter().rposition(|&b| b == b'/') {
        Some(i) => (&tok[..=i], &tok[i + 1..]),
        None => (b"", tok),
    }
}

/// HIST-1：内存环上限（ironclad 同款 50）。
pub const HIST_CAP: usize = 50;

/// 入环。空行跳过；与当前最新一条相同则跳过。`head` 为下一写入下标。
pub fn hist_push(
    store: &mut [[u8; LINE_CAP]],
    lens: &mut [u16],
    count: &mut usize,
    head: &mut usize,
    line: &[u8],
) {
    if line.is_empty() || store.is_empty() || lens.len() < store.len() {
        return;
    }
    let cap = store.len().min(HIST_CAP);
    if *count > 0 {
        let last = (*head + cap - 1) % cap;
        let n = lens[last] as usize;
        if n == line.len() && &store[last][..n] == line {
            return;
        }
    }
    let i = *head % cap;
    let n = line.len().min(LINE_CAP);
    store[i][..n].copy_from_slice(&line[..n]);
    lens[i] = n as u16;
    *head = (*head + 1) % cap;
    if *count < cap {
        *count += 1;
    }
}

/// `nav`：0 = 编辑中的空/当前行；1 = 最新历史。Up 加一，Down 减一。
pub fn hist_up(count: usize, nav: &mut usize) -> bool {
    if *nav >= count {
        return false;
    }
    *nav += 1;
    true
}

pub fn hist_down(nav: &mut usize) -> bool {
    if *nav == 0 {
        return false;
    }
    *nav -= 1;
    true
}

/// `nav>=1` 时取环中那一条（1 = 最新）。
pub fn hist_get<'a>(
    store: &'a [[u8; LINE_CAP]],
    lens: &[u16],
    count: usize,
    head: usize,
    nav: usize,
) -> Option<&'a [u8]> {
    if nav == 0 || nav > count || store.is_empty() {
        return None;
    }
    let cap = store.len().min(HIST_CAP);
    let idx = (head + cap - nav) % cap;
    let n = lens[idx] as usize;
    Some(&store[idx][..n.min(LINE_CAP)])
}

/// 最旧在前、每条一行（含 `'\n'`）。返回写入字节数。
pub fn hist_dump(
    store: &[[u8; LINE_CAP]],
    lens: &[u16],
    count: usize,
    head: usize,
    out: &mut [u8],
) -> usize {
    let mut w = 0usize;
    for step in (1..=count).rev() {
        let Some(s) = hist_get(store, lens, count, head, step) else {
            continue;
        };
        if w + s.len() + 1 > out.len() {
            break;
        }
        out[w..w + s.len()].copy_from_slice(s);
        w += s.len();
        out[w] = b'\n';
        w += 1;
    }
    w
}

/// 清空历史环索引。
pub fn hist_clear(count: &mut usize, head: &mut usize) {
    *count = 0;
    *head = 0;
}

/// 生成 `history` 编号前缀（3 列右对齐 + 两空格，如 `"  1  "`、`" 10  "`）。
pub fn hist_index_prefix(num: usize, out: &mut [u8; 8]) -> &[u8] {
    let mut digits = [0u8; 6];
    let mut d = digits.len();
    let mut v = num;
    loop {
        d -= 1;
        digits[d] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    let dlen = digits.len() - d;
    let pad = 3usize.saturating_sub(dlen);
    let mut w = 0usize;
    for _ in 0..pad {
        out[w] = b' ';
        w += 1;
    }
    let take = dlen.min(out.len() - w - 2);
    out[w..w + take].copy_from_slice(&digits[d..d + take]);
    w += take;
    out[w] = b' ';
    out[w + 1] = b' ';
    &out[..w + 2]
}

/// 从文本重建环（先清空）。空行跳过。
pub fn hist_load_text(
    store: &mut [[u8; LINE_CAP]],
    lens: &mut [u16],
    count: &mut usize,
    head: &mut usize,
    data: &[u8],
) {
    *count = 0;
    *head = 0;
    let mut s = 0usize;
    for i in 0..=data.len() {
        let end = if i == data.len() || data[i] == b'\n' {
            i
        } else {
            continue;
        };
        if end > s {
            hist_push(store, lens, count, head, &data[s..end]);
        }
        s = i + 1;
    }
}
