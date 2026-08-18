//! apps-shell 行编辑（Ctrl+A/E、方向键、Tab 补全）。纯逻辑，host 可测。

pub const LINE_CAP: usize = 256;

/// 内建 + `/bin` 命令名（Tab 第一 token；与 BIN_APPS + 内建同步）。
pub const COMMANDS: &[&[u8]] = &[
    b"about",
    b"blake3sum",
    b"blktest",
    b"caps",
    b"cat",
    b"cd",
    b"clear",
    b"cmp",
    b"cp",
    b"dd",
    b"echo",
    b"exit",
    b"feat",
    b"find",
    b"help",
    b"ls",
    b"mkdir",
    b"mv",
    b"ps",
    b"pwd",
    b"rm",
    b"rollback",
    b"run",
    b"shell",
    b"sleep",
    b"snapshot",
    b"sort",
    b"touch",
    b"uniq",
    b"wc",
    b"write",
    b"ws",
];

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
    Ignore,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Esc {
    Idle,
    Esc,
    Csi,
    CsiNum(u8),
}

/// 一字节解码。方向键/Delete 跨多次 getchar，状态跨 NoData 保持。
pub fn decode(esc: &mut Esc, b: u8) -> Option<Key> {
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
        (Esc::Idle, 0x1b) => {
            *esc = Esc::Esc;
            None
        }
        (Esc::Idle, c) if c >= 0x20 && c < 0x7f => Some(Key::Char(c)),
        (Esc::Idle, _) => Some(Key::Ignore),
        (Esc::Esc, b'[') => {
            *esc = Esc::Csi;
            None
        }
        (Esc::Esc, _) => {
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
        (Esc::Csi, b'A' | b'B') => {
            *esc = Esc::Idle;
            Some(Key::Ignore)
        }
        (Esc::Csi, d) if d.is_ascii_digit() => {
            *esc = Esc::CsiNum(d);
            None
        }
        (Esc::Csi, _) => {
            *esc = Esc::Idle;
            Some(Key::Ignore)
        }
        (Esc::CsiNum(b'3'), b'~') => {
            *esc = Esc::Idle;
            Some(Key::Delete)
        }
        (Esc::CsiNum(_), _) => {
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
    if *cur == 0 {
        return;
    }
    let mut i = *cur;
    while i > 0 && buf[i - 1] == b' ' {
        i -= 1;
    }
    while i > 0 && buf[i - 1] != b' ' {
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

pub fn filter_prefix<'a>(cands: &[&'a [u8]], prefix: &[u8], out: &mut [&'a [u8]]) -> usize {
    let mut n = 0usize;
    for &c in cands {
        if c.starts_with(prefix) && n < out.len() {
            out[n] = c;
            n += 1;
        }
    }
    n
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
    if new != old {
        if new > old {
            buf.copy_within(end..*len, start + new);
        } else {
            buf.copy_within(end..*len, start + new);
        }
    }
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
