//! `/bin/edit` 文本缓冲模型、按键解码与 80×24 全屏编辑器（Batch UX-3）。
//!
//! `EditDoc` 与 `decode_edit_key` 为纯 `no_std` 逻辑（宿主机与目标机共用，零堆分配）；
//! 全屏渲染仅在 `riscv64` + `sos-app` 下编译，使用 `sos_services::ansi_fb::FrameBuffer<80, 24>`
//! 与备用屏幕（`\x1b[?1049h`）+ 脏格差分渲染（`diff_render`）。

use crate::line_edit::Esc;

/// `/bin/edit` 固定文档缓冲容量（16 KiB = 4 页 `.bss`，与双 `FrameBuffer<80,24>` 合计仅 8 页）。
pub const EDIT_BUF_CAP: usize = 16_384;
/// 编辑器正文视口可见行数（row 1..=22）。
pub const EDIT_VIEW_ROWS: usize = 22;
/// 行号边栏宽度（`"   1| "` = 6 列）。
pub const EDIT_GUTTER_COLS: usize = 6;
/// 正文可见文本列宽（`80 - 6 = 74` 列）。
pub const EDIT_TEXT_COLS: usize = 80 - EDIT_GUTTER_COLS;

/// 纯 `no_std` 固定容量文档缓冲与光标/滚屏状态（host 可测）。
pub struct EditDoc {
    buf: [u8; EDIT_BUF_CAP],
    len: usize,
    cursor: usize,
    top_line: usize,
    dirty: bool,
}

impl Default for EditDoc {
    fn default() -> Self {
        Self::zeroed()
    }
}

impl EditDoc {
    /// 全零初始化，确保静态实例落入 `.bss` 而非 `.data`。
    pub const fn zeroed() -> Self {
        Self {
            buf: [0; EDIT_BUF_CAP],
            len: 0,
            cursor: 0,
            top_line: 0,
            dirty: false,
        }
    }

    pub fn clear(&mut self) {
        self.len = 0;
        self.cursor = 0;
        self.top_line = 0;
        self.dirty = false;
    }

    /// 供目标机 VFS `read` 直接填充内部缓冲，避免二次 16 KiB 拷贝。
    pub fn raw_buf_mut(&mut self) -> &mut [u8; EDIT_BUF_CAP] {
        &mut self.buf
    }

    /// 配合 [`Self::raw_buf_mut`] 完成装载后初始化长度与光标状态。
    pub fn init_loaded(&mut self, len: usize) {
        self.len = len.min(EDIT_BUF_CAP);
        self.cursor = 0;
        self.top_line = 0;
        self.dirty = false;
    }

    /// 装载外部字节切片；若完整装入返回 `true`，超容量截断返回 `false`。
    pub fn load(&mut self, data: &[u8]) -> bool {
        let fit = data.len() <= EDIT_BUF_CAP;
        let n = data.len().min(EDIT_BUF_CAP);
        self.buf[..n].copy_from_slice(&data[..n]);
        self.init_loaded(n);
        fit
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn top_line(&self) -> usize {
        self.top_line
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    /// 在光标处插入单字节（仅接受可见 ASCII `0x20..=0x7E` 或 `'\n'`）；满容量时钳制不越界。
    pub fn insert_byte(&mut self, b: u8) -> bool {
        if !(b == b'\n' || (0x20..=0x7e).contains(&b)) {
            return false;
        }
        if self.len >= EDIT_BUF_CAP || self.cursor > self.len {
            return false;
        }
        if self.cursor < self.len {
            self.buf.copy_within(self.cursor..self.len, self.cursor + 1);
        }
        self.buf[self.cursor] = b;
        self.cursor += 1;
        self.len += 1;
        self.dirty = true;
        true
    }

    /// 删除光标前一个字节（位于行首时合并至上一行）。
    pub fn backspace(&mut self) -> bool {
        if self.cursor == 0 || self.cursor > self.len {
            return false;
        }
        self.buf.copy_within(self.cursor..self.len, self.cursor - 1);
        self.cursor -= 1;
        self.len -= 1;
        self.dirty = true;
        true
    }

    /// 删除光标处当前字节（位于行尾时将下一行拼到本行）。
    pub fn delete_at_cursor(&mut self) -> bool {
        if self.cursor >= self.len {
            return false;
        }
        self.buf.copy_within(self.cursor + 1..self.len, self.cursor);
        self.len -= 1;
        self.dirty = true;
        true
    }

    fn line_start_of(&self, offset: usize) -> usize {
        let mut i = offset.min(self.len);
        while i > 0 && self.buf[i - 1] != b'\n' {
            i -= 1;
        }
        i
    }

    fn line_end_of(&self, offset: usize) -> usize {
        let mut i = offset.min(self.len);
        while i < self.len && self.buf[i] != b'\n' {
            i += 1;
        }
        i
    }

    /// 文档逻辑行数（空文档也包含 1 行可编辑行）。
    pub fn line_count(&self) -> usize {
        1 + self.buf[..self.len].iter().filter(|&&b| b == b'\n').count()
    }

    /// 返回第 `target_row` 行（0-based）的字节区间 `(start, end)`（不含 `'\n'`）。
    pub fn line_span(&self, target_row: usize) -> Option<(usize, usize)> {
        let mut row = 0usize;
        let mut start = 0usize;
        for i in 0..self.len {
            if self.buf[i] == b'\n' {
                if row == target_row {
                    return Some((start, i));
                }
                row += 1;
                start = i + 1;
            }
        }
        if row == target_row {
            Some((start, self.len))
        } else {
            None
        }
    }

    /// 返回当前光标所在的 0-based `(row, col)`。
    pub fn cursor_row_col(&self) -> (usize, usize) {
        let cur = self.cursor.min(self.len);
        let row = self.buf[..cur].iter().filter(|&&b| b == b'\n').count();
        let col = cur - self.line_start_of(cur);
        (row, col)
    }

    pub fn move_left(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        self.cursor -= 1;
        true
    }

    pub fn move_right(&mut self) -> bool {
        if self.cursor >= self.len {
            return false;
        }
        self.cursor += 1;
        true
    }

    pub fn move_home(&mut self) {
        self.cursor = self.line_start_of(self.cursor);
    }

    pub fn move_end(&mut self) {
        self.cursor = self.line_end_of(self.cursor);
    }

    pub fn move_up(&mut self) -> bool {
        let (row, col) = self.cursor_row_col();
        if row == 0 {
            return false;
        }
        if let Some((s, e)) = self.line_span(row - 1) {
            self.cursor = s + col.min(e - s);
            true
        } else {
            false
        }
    }

    pub fn move_down(&mut self) -> bool {
        let (row, col) = self.cursor_row_col();
        if let Some((s, e)) = self.line_span(row + 1) {
            self.cursor = s + col.min(e - s);
            true
        } else {
            false
        }
    }

    pub fn page_up(&mut self, rows: usize) {
        let step = rows.max(1);
        let (row, col) = self.cursor_row_col();
        let target = row.saturating_sub(step);
        self.top_line = self.top_line.saturating_sub(step);
        if let Some((s, e)) = self.line_span(target) {
            self.cursor = s + col.min(e - s);
        }
    }

    pub fn page_down(&mut self, rows: usize) {
        let step = rows.max(1);
        let (row, col) = self.cursor_row_col();
        let max_row = self.line_count().saturating_sub(1);
        let target = (row + step).min(max_row);
        self.top_line = (self.top_line + step).min(max_row);
        if let Some((s, e)) = self.line_span(target) {
            self.cursor = s + col.min(e - s);
        }
    }

    /// 调整 `top_line` 确保光标所在行落在 `[top_line, top_line + view_rows)` 视口内。
    pub fn ensure_visible(&mut self, view_rows: usize) {
        if view_rows == 0 {
            return;
        }
        let (row, _) = self.cursor_row_col();
        if row < self.top_line {
            self.top_line = row;
        } else if row >= self.top_line + view_rows {
            self.top_line = row + 1 - view_rows;
        }
    }
}

/// `/bin/edit` 按键事件（host 可测）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKey {
    Char(u8),
    Tab,
    Enter,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Save,
    Quit,
    Redraw,
}

/// 逐字节解码 `/bin/edit` 输入（含 `Ctrl-S`/`Ctrl-Q`/`Ctrl-L`/`Ctrl-A`/`Ctrl-E`、ANSI 方向/翻页键与 Bracketed Paste 过滤）。
pub fn decode_edit_key(esc: &mut Esc, b: u8) -> Option<EditKey> {
    if !matches!(*esc, Esc::Idle) && b == 0x1b {
        *esc = Esc::Esc;
        return None;
    }
    match (*esc, b) {
        (Esc::Idle, 0x13) => Some(EditKey::Save),
        (Esc::Idle, 0x11) => Some(EditKey::Quit),
        (Esc::Idle, 0x0c) => Some(EditKey::Redraw),
        (Esc::Idle, 0x01) => Some(EditKey::Home),
        (Esc::Idle, 0x05) => Some(EditKey::End),
        (Esc::Idle, b'\r' | b'\n') => Some(EditKey::Enter),
        (Esc::Idle, 0x7f | 0x08) => Some(EditKey::Backspace),
        (Esc::Idle, 0x09) => Some(EditKey::Tab),
        (Esc::Idle, 0x1b) => {
            *esc = Esc::Esc;
            None
        }
        (Esc::Idle, c) if (0x20..=0x7e).contains(&c) => Some(EditKey::Char(c)),
        (Esc::Idle, _) => None,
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
            None
        }
        (Esc::Ss3, b'A') => {
            *esc = Esc::Idle;
            Some(EditKey::Up)
        }
        (Esc::Ss3, b'B') => {
            *esc = Esc::Idle;
            Some(EditKey::Down)
        }
        (Esc::Ss3, b'C') => {
            *esc = Esc::Idle;
            Some(EditKey::Right)
        }
        (Esc::Ss3, b'D') => {
            *esc = Esc::Idle;
            Some(EditKey::Left)
        }
        (Esc::Ss3, b'H') => {
            *esc = Esc::Idle;
            Some(EditKey::Home)
        }
        (Esc::Ss3, b'F') => {
            *esc = Esc::Idle;
            Some(EditKey::End)
        }
        (Esc::Ss3, _) => {
            *esc = Esc::Idle;
            None
        }
        (Esc::Csi, b'A') => {
            *esc = Esc::Idle;
            Some(EditKey::Up)
        }
        (Esc::Csi, b'B') => {
            *esc = Esc::Idle;
            Some(EditKey::Down)
        }
        (Esc::Csi, b'C') => {
            *esc = Esc::Idle;
            Some(EditKey::Right)
        }
        (Esc::Csi, b'D') => {
            *esc = Esc::Idle;
            Some(EditKey::Left)
        }
        (Esc::Csi, b'H') => {
            *esc = Esc::Idle;
            Some(EditKey::Home)
        }
        (Esc::Csi, b'F') => {
            *esc = Esc::Idle;
            Some(EditKey::End)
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
            None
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
            Some(EditKey::Home)
        }
        (Esc::CsiParam(3), b'~') => {
            *esc = Esc::Idle;
            Some(EditKey::Delete)
        }
        (Esc::CsiParam(4 | 8), b'~') => {
            *esc = Esc::Idle;
            Some(EditKey::End)
        }
        (Esc::CsiParam(5), b'~') => {
            *esc = Esc::Idle;
            Some(EditKey::PageUp)
        }
        (Esc::CsiParam(6), b'~') => {
            *esc = Esc::Idle;
            Some(EditKey::PageDown)
        }
        (Esc::CsiParam(_), _) => {
            *esc = Esc::Idle;
            None
        }
        (Esc::CsiIgnore, c) if (0x20..=0x3f).contains(&c) => None,
        (Esc::CsiIgnore, _) => {
            *esc = Esc::Idle;
            None
        }
    }
}

#[cfg(all(feature = "sos-app", target_arch = "riscv64", target_os = "none"))]
mod runtime {
    use super::*;
    use crate::cmd::{is_help_opt, vfs_err_msg, EDIT_HELP};
    use crate::file_readers::print_vfs_cmd_err;
    use crate::line_edit::collapse_crlf;
    use core::cell::UnsafeCell;
    use shared::Error;
    use sos_services::ansi_fb::{Cell, Color, FrameBuffer, DEFAULT_COLS, DEFAULT_ROWS};
    use sos_services::app_vfs::Client;
    use sos_services::console::{decimal_bytes, putstr};
    use sos_services::syscall;
    use sos_services::vfs_protocol::{ERR_NOENT, ERR_NOSPC};

    const ALT_SCREEN_ENTER: &str = "\x1b[?1049h";
    const ALT_SCREEN_EXIT: &str = "\x1b[?25h\x1b[?1049l\x1b[0m";
    const POLL_YIELD_TICKS: u64 = 40_000;

    struct DocCell(UnsafeCell<EditDoc>);
    unsafe impl Sync for DocCell {}
    static DOC: DocCell = DocCell(UnsafeCell::new(EditDoc::zeroed()));

    struct FbCell(UnsafeCell<FrameBuffer<DEFAULT_COLS, DEFAULT_ROWS>>);
    unsafe impl Sync for FbCell {}
    static CURR_FB: FbCell = FbCell(UnsafeCell::new(FrameBuffer::zeroed()));
    static PREV_FB: FbCell = FbCell(UnsafeCell::new(FrameBuffer::zeroed()));

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum StatusKind {
        Default,
        Info,
        Warn,
        Error,
    }

    struct StatusLine {
        buf: [u8; 78],
        len: usize,
        kind: StatusKind,
    }

    impl StatusLine {
        const fn empty() -> Self {
            Self {
                buf: [0; 78],
                len: 0,
                kind: StatusKind::Default,
            }
        }

        fn clear(&mut self) {
            self.len = 0;
            self.kind = StatusKind::Default;
        }

        fn set(&mut self, kind: StatusKind, parts: &[&[u8]]) {
            self.len = 0;
            self.kind = kind;
            for p in parts {
                let avail = self.buf.len().saturating_sub(self.len);
                let n = p.len().min(avail);
                self.buf[self.len..self.len + n].copy_from_slice(&p[..n]);
                self.len += n;
            }
        }

        fn as_bytes(&self) -> &[u8] {
            &self.buf[..self.len]
        }
    }

    fn emit_console(bytes: &[u8]) {
        for &b in bytes {
            syscall::putchar(b);
        }
    }

    fn emit_cursor_pos(row1: usize, col1: usize) {
        let mut buf = [0u8; 24];
        buf[0] = 0x1b;
        buf[1] = b'[';
        let mut pos = 2usize;
        let mut rtmp = [0u8; 20];
        let rb = decimal_bytes(row1, &mut rtmp);
        buf[pos..pos + rb.len()].copy_from_slice(rb);
        pos += rb.len();
        buf[pos] = b';';
        pos += 1;
        let mut ctmp = [0u8; 20];
        let cb = decimal_bytes(col1, &mut ctmp);
        buf[pos..pos + cb.len()].copy_from_slice(cb);
        pos += cb.len();
        buf[pos] = b'H';
        pos += 1;
        emit_console(&buf[..pos]);
    }

    fn fill_row(
        fb: &mut FrameBuffer<DEFAULT_COLS, DEFAULT_ROWS>,
        y: usize,
        fg: Color,
        bg: Color,
        bold: bool,
    ) {
        let cell = Cell::new(b' ', fg, bg, bold);
        for x in 0..DEFAULT_COLS {
            fb.set_cell(x, y, cell);
        }
    }

    fn push_slice(dst: &mut [u8], pos: &mut usize, src: &[u8]) {
        let avail = dst.len().saturating_sub(*pos);
        let n = src.len().min(avail);
        dst[*pos..*pos + n].copy_from_slice(&src[..n]);
        *pos += n;
    }

    fn compose_frame(
        fb: &mut FrameBuffer<DEFAULT_COLS, DEFAULT_ROWS>,
        doc: &EditDoc,
        path: &str,
        is_new: bool,
        status: &StatusLine,
    ) -> (usize, usize) {
        fb.clear(Color::Default, Color::Default);

        let (cur_row, cur_col) = doc.cursor_row_col();
        let left_col = if cur_col >= EDIT_TEXT_COLS {
            cur_col + 1 - EDIT_TEXT_COLS
        } else {
            0
        };

        // 1. 顶栏（Row 0，蓝底白字加粗）
        fill_row(fb, 0, Color::White, Color::Blue, true);
        let mut hdr = [0u8; 80];
        let mut hlen = 0usize;
        push_slice(&mut hdr, &mut hlen, b" edit: ");
        let pb = path.as_bytes();
        let max_path = 30usize;
        if pb.len() <= max_path {
            push_slice(&mut hdr, &mut hlen, pb);
        } else {
            push_slice(&mut hdr, &mut hlen, b"...");
            push_slice(&mut hdr, &mut hlen, &pb[pb.len() - (max_path - 3)..]);
        }
        if doc.is_dirty() {
            push_slice(&mut hdr, &mut hlen, b"  [modified]");
        } else if is_new {
            push_slice(&mut hdr, &mut hlen, b"  [new file]");
        } else {
            push_slice(&mut hdr, &mut hlen, b"  [saved]");
        }
        let mut num_buf = [0u8; 20];
        push_slice(&mut hdr, &mut hlen, b"  Ln ");
        push_slice(&mut hdr, &mut hlen, decimal_bytes(cur_row + 1, &mut num_buf));
        push_slice(&mut hdr, &mut hlen, b", Col ");
        push_slice(&mut hdr, &mut hlen, decimal_bytes(cur_col + 1, &mut num_buf));
        push_slice(&mut hdr, &mut hlen, b"  ");
        push_slice(&mut hdr, &mut hlen, decimal_bytes(doc.len(), &mut num_buf));
        push_slice(&mut hdr, &mut hlen, b"B");
        fb.draw_text(0, 0, DEFAULT_COLS, &hdr[..hlen], Color::White, Color::Blue, true);

        // 2. 正文视口（Rows 1..=22，每行含 4 位行号 + "| " 边栏 + 74 列文本）
        let total_lines = doc.line_count();
        let bytes = doc.as_bytes();
        let mut cur_line_idx = 0usize;
        let mut line_start = 0usize;
        let mut i = 0usize;
        let top = doc.top_line();

        // 一次线性扫描定位到 top_line，避免 22 次重复扫全文件。
        while cur_line_idx < top && i < bytes.len() {
            if bytes[i] == b'\n' {
                cur_line_idx += 1;
                line_start = i + 1;
            }
            i += 1;
        }

        for vis in 0..EDIT_VIEW_ROWS {
            let y = 1 + vis;
            let row = top + vis;
            if row >= total_lines {
                fb.draw_text(0, y, EDIT_GUTTER_COLS, b"   ~  ", Color::Blue, Color::Default, false);
                continue;
            }
            let mut end = line_start;
            while end < bytes.len() && bytes[end] != b'\n' {
                end += 1;
            }
            let line = &bytes[line_start..end];
            line_start = if end < bytes.len() { end + 1 } else { end };

            let mut gutter = *b"    | ";
            let mut db = [0u8; 20];
            let digits = decimal_bytes(row + 1, &mut db);
            let dlen = digits.len().min(4);
            gutter[4 - dlen..4].copy_from_slice(&digits[digits.len() - dlen..]);
            let is_cur_line = row == cur_row;
            fb.draw_text(
                0,
                y,
                EDIT_GUTTER_COLS,
                &gutter,
                if is_cur_line { Color::Yellow } else { Color::Cyan },
                Color::Default,
                is_cur_line,
            );

            if left_col < line.len() {
                fb.draw_text(
                    EDIT_GUTTER_COLS,
                    y,
                    EDIT_TEXT_COLS,
                    &line[left_col..],
                    Color::Default,
                    Color::Default,
                    false,
                );
            }
        }

        // 3. 底栏状态 / 快捷键提示（Row 23）
        let (fg, bg, bold, msg): (Color, Color, bool, &[u8]) = match status.kind {
            StatusKind::Default => (
                Color::Black,
                Color::Cyan,
                false,
                b" Ctrl-S:save  Ctrl-Q:quit  Arrows/Home/End/PgUp/PgDn  Ctrl-L:redraw",
            ),
            StatusKind::Info => (Color::Black, Color::Green, true, status.as_bytes()),
            StatusKind::Warn => (Color::Black, Color::Yellow, true, status.as_bytes()),
            StatusKind::Error => (Color::White, Color::Red, true, status.as_bytes()),
        };
        fill_row(fb, DEFAULT_ROWS - 1, fg, bg, bold);
        fb.draw_text(0, DEFAULT_ROWS - 1, DEFAULT_COLS, msg, fg, bg, bold);

        let screen_row1 = 1 + (cur_row.saturating_sub(top)) + 1;
        let screen_col1 = EDIT_GUTTER_COLS + (cur_col.saturating_sub(left_col)) + 1;
        (screen_row1.clamp(2, DEFAULT_ROWS - 1), screen_col1.clamp(EDIT_GUTTER_COLS + 1, DEFAULT_COLS))
    }

    pub fn edit() -> u32 {
        let Some(raw0) = sos_app::arg(0) else {
            putstr("edit: usage: edit <path>\n");
            return 1;
        };
        let Ok(path) = core::str::from_utf8(raw0) else {
            putstr("edit: usage: edit <path>\n");
            return 1;
        };
        if sos_app::arg(1).is_some() {
            putstr("edit: usage: edit <path>\n");
            return 1;
        }
        if is_help_opt(path) {
            putstr(EDIT_HELP);
            return 0;
        }
        if path.is_empty() {
            putstr("edit: usage: edit <path>\n");
            return 1;
        }

        // SAFETY: `/bin/edit` 为单线程独立进程，独占 `.bss` 中文档与双帧缓冲。
        let doc = unsafe { &mut *DOC.0.get() };
        let curr = unsafe { &mut *CURR_FB.0.get() };
        let prev = unsafe { &mut *PREV_FB.0.get() };

        let mut vfs = Client::new();
        let mut is_new = false;
        let mut status = StatusLine::empty();
        match vfs.read(path.as_bytes(), doc.raw_buf_mut()) {
            Ok(n) => doc.init_loaded(n),
            Err(ERR_NOENT) => {
                doc.clear();
                is_new = true;
            }
            Err(ERR_NOSPC) => {
                putstr("edit: ");
                putstr(path);
                putstr(": file too large (max 16384 bytes)\n");
                return 1;
            }
            Err(code) => {
                print_vfs_cmd_err("edit", path, code, false);
                return 1;
            }
        }

        putstr(ALT_SCREEN_ENTER);
        putstr("\x1b[?25l");
        let (cr, cc) = compose_frame(curr, doc, path, is_new, &status);
        curr.render_ansi_fullscreen(&mut emit_console);
        prev.copy_from(curr);
        emit_cursor_pos(cr, cc);
        putstr("\x1b[?25h");

        let mut esc = Esc::Idle;
        let mut prev_was_cr = false;
        let mut quit_warn = false;

        loop {
            let (err, first_ch) = syscall::getchar();
            if err != Error::Success {
                syscall::yield_wait(POLL_YIELD_TICKS);
                continue;
            }

            let mut need_render = false;
            let mut full_redraw = false;
            let mut should_quit = false;

            // 单轮优先消费一小组连续到达的键（减少快速输入/脚本注入的冗余帧刷新），
            // 遇 Save/Quit/Redraw 立即结束本批并刷新画面。
            let mut pending = Some(first_ch);
            for _ in 0..16 {
                let Some(ch) = pending else {
                    break;
                };
                if !collapse_crlf(&mut prev_was_cr, ch) {
                    if let Some(key) = decode_edit_key(&mut esc, ch) {
                        if key != EditKey::Quit {
                            quit_warn = false;
                        }
                        match key {
                            EditKey::Save => {
                                match vfs.write(path.as_bytes(), doc.as_bytes()) {
                                    Ok(n) => {
                                        doc.mark_saved();
                                        is_new = false;
                                        let mut db = [0u8; 20];
                                        let digits = decimal_bytes(n, &mut db);
                                        status.set(StatusKind::Info, &[b" Saved ", digits, b" bytes"]);
                                    }
                                    Err(code) => {
                                        status.set(
                                            StatusKind::Error,
                                            &[b" Save failed: ", vfs_err_msg(code).as_bytes()],
                                        );
                                    }
                                }
                                need_render = true;
                                break;
                            }
                            EditKey::Quit => {
                                if !doc.is_dirty() || quit_warn {
                                    should_quit = true;
                                    break;
                                }
                                quit_warn = true;
                                status.set(
                                    StatusKind::Warn,
                                    &[b" Unsaved changes! Ctrl-S to save or Ctrl-Q again to quit"],
                                );
                                need_render = true;
                                break;
                            }
                            EditKey::Redraw => {
                                status.clear();
                                full_redraw = true;
                                need_render = true;
                                break;
                            }
                            EditKey::Char(c) => {
                                if !doc.insert_byte(c) {
                                    status.set(StatusKind::Warn, &[b" Buffer full (16384B max)"]);
                                } else {
                                    status.clear();
                                }
                                need_render = true;
                            }
                            EditKey::Tab => {
                                let ok = doc.insert_byte(b' ') && doc.insert_byte(b' ');
                                if !ok {
                                    status.set(StatusKind::Warn, &[b" Buffer full (16384B max)"]);
                                } else {
                                    status.clear();
                                }
                                need_render = true;
                            }
                            EditKey::Enter => {
                                if !doc.insert_byte(b'\n') {
                                    status.set(StatusKind::Warn, &[b" Buffer full (16384B max)"]);
                                } else {
                                    status.clear();
                                }
                                need_render = true;
                            }
                            EditKey::Backspace => {
                                if doc.backspace() {
                                    status.clear();
                                    need_render = true;
                                }
                            }
                            EditKey::Delete => {
                                if doc.delete_at_cursor() {
                                    status.clear();
                                    need_render = true;
                                }
                            }
                            EditKey::Left => {
                                if doc.move_left() {
                                    status.clear();
                                    need_render = true;
                                }
                            }
                            EditKey::Right => {
                                if doc.move_right() {
                                    status.clear();
                                    need_render = true;
                                }
                            }
                            EditKey::Up => {
                                if doc.move_up() {
                                    status.clear();
                                    need_render = true;
                                }
                            }
                            EditKey::Down => {
                                if doc.move_down() {
                                    status.clear();
                                    need_render = true;
                                }
                            }
                            EditKey::Home => {
                                doc.move_home();
                                status.clear();
                                need_render = true;
                            }
                            EditKey::End => {
                                doc.move_end();
                                status.clear();
                                need_render = true;
                            }
                            EditKey::PageUp => {
                                doc.page_up(EDIT_VIEW_ROWS);
                                status.clear();
                                need_render = true;
                            }
                            EditKey::PageDown => {
                                doc.page_down(EDIT_VIEW_ROWS);
                                status.clear();
                                need_render = true;
                            }
                        }
                    }
                }
                let (nerr, nch) = syscall::getchar();
                pending = if nerr == Error::Success { Some(nch) } else { None };
            }

            if should_quit {
                break;
            }
            if need_render {
                doc.ensure_visible(EDIT_VIEW_ROWS);
                putstr("\x1b[?25l");
                let (cr, cc) = compose_frame(curr, doc, path, is_new, &status);
                if full_redraw {
                    curr.render_ansi_fullscreen(&mut emit_console);
                } else {
                    let _ = curr.diff_render(prev, &mut emit_console);
                }
                prev.copy_from(curr);
                emit_cursor_pos(cr, cc);
                putstr("\x1b[?25h");
            }
        }

        putstr(ALT_SCREEN_EXIT);
        0
    }
}

#[cfg(all(feature = "sos-app", target_arch = "riscv64", target_os = "none"))]
pub use runtime::edit;
