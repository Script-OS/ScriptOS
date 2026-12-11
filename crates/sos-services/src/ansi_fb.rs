//! 纯 `no_std` ANSI/VT100 字符网格帧缓冲与脏格差分渲染器（Phase 2.4b A5）。
//!
//! 设计不变量：
//! - 零堆分配、固定尺寸泛型网格 `FrameBuffer<W, H>`（默认 `80×24`，每格 4 字节，共 7,680 字节）；
//! - 严格边界裁剪：任何越界坐标或溢出矩形均静默裁剪，绝不 panic；
//! - 防控制序列注入：所有 `< 0x20 || >= 0x7f` 字节在写入与渲染阶段均替换为 `' '`（`0x20`），
//!   未受信任的进程名、路径或遥测字段绝不可能向终端注入原始 ANSI/ESC 序列；
//! - 差分渲染：`diff_render` 仅对相邻脏格连续区间输出光标定位（`\x1b[<row>;<col>H`）与 SGR 样式增量，
//!   两帧一致时返回 `(0, 0)` 且零输出。

pub const DEFAULT_COLS: usize = 80;
pub const DEFAULT_ROWS: usize = 24;

/// ANSI 标准 8 色 + 终端默认色（1 字节存储）。
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    Default = 0,
    Black = 1,
    Red = 2,
    Green = 3,
    Yellow = 4,
    Blue = 5,
    Magenta = 6,
    Cyan = 7,
    White = 8,
}

impl Color {
    /// 返回 ANSI SGR 前景色码（`30..=37` 或默认 `39`）。
    #[inline]
    pub const fn fg_code(self) -> u8 {
        match self {
            Color::Default => 39,
            Color::Black => 30,
            Color::Red => 31,
            Color::Green => 32,
            Color::Yellow => 33,
            Color::Blue => 34,
            Color::Magenta => 35,
            Color::Cyan => 36,
            Color::White => 37,
        }
    }

    /// 返回 ANSI SGR 背景色码（`40..=47` 或默认 `49`）。
    #[inline]
    pub const fn bg_code(self) -> u8 {
        match self {
            Color::Default => 49,
            Color::Black => 40,
            Color::Red => 41,
            Color::Green => 42,
            Color::Yellow => 43,
            Color::Blue => 44,
            Color::Magenta => 45,
            Color::Cyan => 46,
            Color::White => 47,
        }
    }
}

/// 净化单字节：阻断任何控制字符与非 ASCII 字节，防止向串口/终端注入 ESC 序列。
#[inline]
pub const fn sanitize_byte(ch: u8) -> u8 {
    if ch < 0x20 || ch >= 0x7f {
        b' '
    } else {
        ch
    }
}

/// 单个字符单元（严格 4 字节：`80×24 = 7,680` 字节）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub ch: u8,
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
}

const _: () = assert!(core::mem::size_of::<Cell>() == 4);

impl Cell {
    pub const BLANK: Self = Self {
        ch: b' ',
        fg: Color::Default,
        bg: Color::Default,
        bold: false,
    };

    /// 全零单元，专供 `.bss` 静态帧缓冲初始化（避免增大磁盘 ELF 体积）。
    pub const ZEROED: Self = Self {
        ch: 0,
        fg: Color::Default,
        bg: Color::Default,
        bold: false,
    };

    #[inline]
    pub const fn new(ch: u8, fg: Color, bg: Color, bold: bool) -> Self {
        Self {
            ch: sanitize_byte(ch),
            fg,
            bg,
            bold,
        }
    }
}

/// 面板矩形区域。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

/// 固定尺寸字符网格帧缓冲。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameBuffer<const W: usize, const H: usize> {
    cells: [[Cell; W]; H],
}

impl<const W: usize, const H: usize> Default for FrameBuffer<W, H> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const W: usize, const H: usize> FrameBuffer<W, H> {
    /// 构造空白帧缓冲（全部填充 `Cell::BLANK`）。
    pub const fn new() -> Self {
        Self {
            cells: [[Cell::BLANK; W]; H],
        }
    }

    /// 构造全零帧缓冲，确保静态变量落入 `.bss` 而非 `.data`；使用前请调用 `clear`。
    pub const fn zeroed() -> Self {
        Self {
            cells: [[Cell::ZEROED; W]; H],
        }
    }

    /// 原地复制另一帧内容（逐行拷贝，不产生大栈临时对象）。
    pub fn copy_from(&mut self, other: &Self) {
        let mut y = 0;
        while y < H {
            self.cells[y] = other.cells[y];
            y += 1;
        }
    }

    /// 以空格与指定配色清空整帧。
    pub fn clear(&mut self, fg: Color, bg: Color) {
        let blank = Cell {
            ch: b' ',
            fg,
            bg,
            bold: false,
        };
        let mut y = 0;
        while y < H {
            let mut x = 0;
            while x < W {
                self.cells[y][x] = blank;
                x += 1;
            }
            y += 1;
        }
    }

    /// 边界安全写入单元并净化字符字节。
    #[inline]
    pub fn set_cell(&mut self, x: usize, y: usize, mut cell: Cell) {
        if x < W && y < H {
            cell.ch = sanitize_byte(cell.ch);
            self.cells[y][x] = cell;
        }
    }

    /// 边界安全读取单元。
    #[inline]
    pub fn get_cell(&self, x: usize, y: usize) -> Option<Cell> {
        if x < W && y < H {
            Some(self.cells[y][x])
        } else {
            None
        }
    }

    /// 边界裁剪 + 控制字节净化的单行文本绘制。
    pub fn draw_text(
        &mut self,
        x: usize,
        y: usize,
        max_w: usize,
        text: &[u8],
        fg: Color,
        bg: Color,
        bold: bool,
    ) {
        if y >= H || x >= W || max_w == 0 {
            return;
        }
        let avail = (W - x).min(max_w);
        let len = text.len().min(avail);
        let mut i = 0;
        while i < len {
            self.cells[y][x + i] = Cell::new(text[i], fg, bg, bold);
            i += 1;
        }
    }

    /// 绘制 ASCII 线框（`+---+` / `|...|`）并在顶边嵌入净化后的标题。
    pub fn draw_box(&mut self, rect: Rect, title: &[u8], fg: Color, bg: Color) {
        if rect.w < 2 || rect.h < 2 {
            return;
        }
        let right = match rect.x.checked_add(rect.w - 1) {
            Some(v) => v,
            None => return,
        };
        let bottom = match rect.y.checked_add(rect.h - 1) {
            Some(v) => v,
            None => return,
        };

        let horiz = Cell::new(b'-', fg, bg, false);
        let vert = Cell::new(b'|', fg, bg, false);
        let corner = Cell::new(b'+', fg, bg, false);
        let fill = Cell::new(b' ', fg, bg, false);

        // 先填充内部区域并绘制左右竖边（限制在可视高度内避免无界循环）。
        let y_end = bottom.min(H);
        let x_inner_end = right.min(W);
        let mut y = rect.y.saturating_add(1);
        while y < y_end {
            self.set_cell(rect.x, y, vert);
            let mut x = rect.x.saturating_add(1);
            while x < x_inner_end {
                self.cells[y][x] = fill;
                x += 1;
            }
            self.set_cell(right, y, vert);
            y += 1;
        }

        // 顶边与底边水平线 + 四角。
        let mut x = rect.x.saturating_add(1);
        while x < x_inner_end {
            self.set_cell(x, rect.y, horiz);
            self.set_cell(x, bottom, horiz);
            x += 1;
        }
        self.set_cell(rect.x, rect.y, corner);
        self.set_cell(right, rect.y, corner);
        self.set_cell(rect.x, bottom, corner);
        self.set_cell(right, bottom, corner);

        // 顶边嵌入标题：`+ Title ---+`（仅在宽度足够容纳左右留白与至少 1 字节标题时）。
        if !title.is_empty() && rect.w >= 5 {
            let max_title = rect.w - 4;
            let tlen = title.len().min(max_title);
            self.set_cell(rect.x + 1, rect.y, Cell::new(b' ', fg, bg, false));
            self.draw_text(rect.x + 2, rect.y, tlen, title, fg, bg, true);
            self.set_cell(rect.x + 2 + tlen, rect.y, Cell::new(b' ', fg, bg, false));
        }
    }

    /// 绘制固定宽度进度/占用条 `[####....]`；对 `total == 0` 与 `filled > total` 安全不溢出。
    pub fn draw_bar(
        &mut self,
        x: usize,
        y: usize,
        width: usize,
        filled: usize,
        total: usize,
        fg: Color,
        bg: Color,
    ) {
        if width < 2 || y >= H || x >= W {
            return;
        }
        let inner = width - 2;
        let fill_cells = if total == 0 || inner == 0 {
            0
        } else {
            let clamped = filled.min(total);
            if clamped == total {
                inner
            } else if total <= usize::MAX / inner {
                (clamped * inner) / total
            } else {
                // 防止超大数值乘法溢出：先按 inner 缩放分母。
                let step = (total / inner).max(1);
                (clamped / step).min(inner)
            }
        };

        self.set_cell(x, y, Cell::new(b'[', fg, bg, false));
        let mut i = 0;
        while i < inner {
            let cell = if i < fill_cells {
                Cell::new(b'#', fg, bg, true)
            } else {
                Cell::new(b'.', Color::Default, bg, false)
            };
            if let Some(cx) = x.checked_add(1 + i) {
                self.set_cell(cx, y, cell);
            }
            i += 1;
        }
        if let Some(end_x) = x.checked_add(width - 1) {
            self.set_cell(end_x, y, Cell::new(b']', fg, bg, false));
        }
    }

    /// 渲染为纯文本（逐行裁去尾随空格 + `'\n'`），管道友好且无转义序列。
    pub fn render_plain<F: FnMut(&[u8])>(&self, emit: &mut F) -> usize {
        let mut total = 0usize;
        let mut row_buf = [0u8; W];
        let mut y = 0;
        while y < H {
            let mut end = W;
            while end > 0 && sanitize_byte(self.cells[y][end - 1].ch) == b' ' {
                end -= 1;
            }
            let mut x = 0;
            while x < end {
                row_buf[x] = sanitize_byte(self.cells[y][x].ch);
                x += 1;
            }
            if end > 0 {
                emit(&row_buf[..end]);
                total += end;
            }
            emit(b"\n");
            total += 1;
            y += 1;
        }
        total
    }

    /// 全帧 ANSI/VT100 渲染（清屏归位 + SGR 增量样式 + 末尾复位 `\x1b[0m\n`）。
    pub fn render_ansi<F: FnMut(&[u8])>(&self, emit: &mut F) -> usize {
        let mut total = 0usize;
        let init = b"\x1b[2J\x1b[H\x1b[0m";
        emit(init);
        total += init.len();

        let mut cur_fg = Color::Default;
        let mut cur_bg = Color::Default;
        let mut cur_bold = false;
        let mut chunk = [0u8; W];

        let mut y = 0;
        while y < H {
            let mut end = W;
            while end > 0 {
                let c = self.cells[y][end - 1];
                if sanitize_byte(c.ch) == b' ' && c.bg == Color::Default {
                    end -= 1;
                } else {
                    break;
                }
            }
            let mut x = 0;
            while x < end {
                let c = self.cells[y][x];
                if c.fg != cur_fg || c.bg != cur_bg || c.bold != cur_bold {
                    total += emit_sgr(c.fg, c.bg, c.bold, emit);
                    cur_fg = c.fg;
                    cur_bg = c.bg;
                    cur_bold = c.bold;
                }
                let run_start = x;
                while x < end {
                    let next = self.cells[y][x];
                    if next.fg != cur_fg || next.bg != cur_bg || next.bold != cur_bold {
                        break;
                    }
                    chunk[x - run_start] = sanitize_byte(next.ch);
                    x += 1;
                }
                let run_len = x - run_start;
                emit(&chunk[..run_len]);
                total += run_len;
            }
            if cur_bg != Color::Default {
                emit(b"\x1b[0m");
                total += 4;
                cur_fg = Color::Default;
                cur_bg = Color::Default;
                cur_bold = false;
            }
            if y + 1 < H {
                emit(b"\n");
                total += 1;
            }
            y += 1;
        }
        let reset = b"\x1b[0m\n";
        emit(reset);
        total += reset.len();
        total
    }

    /// 全屏无滚屏 ANSI/VT100 渲染（专供全屏交互监视器，如 `/bin/top`）：
    /// 逐行显式定位 `\x1b[<row>;1H`，全程不发射 `\n`，避免 80×24 终端末行滚动吞掉首行。
    pub fn render_ansi_fullscreen<F: FnMut(&[u8])>(&self, emit: &mut F) -> usize {
        let mut total = 0usize;
        let init = b"\x1b[2J\x1b[0m";
        emit(init);
        total += init.len();

        let mut cur_fg = Color::Default;
        let mut cur_bg = Color::Default;
        let mut cur_bold = false;
        let mut chunk = [0u8; W];

        let mut y = 0;
        while y < H {
            total += emit_cursor_move(y + 1, 1, emit);
            let mut end = W;
            while end > 0 {
                let c = self.cells[y][end - 1];
                if sanitize_byte(c.ch) == b' ' && c.bg == Color::Default {
                    end -= 1;
                } else {
                    break;
                }
            }
            let mut x = 0;
            while x < end {
                let c = self.cells[y][x];
                if c.fg != cur_fg || c.bg != cur_bg || c.bold != cur_bold {
                    total += emit_sgr(c.fg, c.bg, c.bold, emit);
                    cur_fg = c.fg;
                    cur_bg = c.bg;
                    cur_bold = c.bold;
                }
                let run_start = x;
                while x < end {
                    let next = self.cells[y][x];
                    if next.fg != cur_fg || next.bg != cur_bg || next.bold != cur_bold {
                        break;
                    }
                    chunk[x - run_start] = sanitize_byte(next.ch);
                    x += 1;
                }
                let run_len = x - run_start;
                emit(&chunk[..run_len]);
                total += run_len;
            }
            if cur_bg != Color::Default {
                emit(b"\x1b[0m");
                total += 4;
                cur_fg = Color::Default;
                cur_bg = Color::Default;
                cur_bold = false;
            }
            y += 1;
        }
        let reset = b"\x1b[0m";
        emit(reset);
        total += reset.len();
        total
    }

    /// 脏格差分渲染：仅对 `self != prev` 的连续区间发射光标移动与 SGR 增量。
    /// 返回 `(dirty_cells, emitted_bytes)`；两帧完全相同时返回 `(0, 0)`。
    pub fn diff_render<F: FnMut(&[u8])>(&self, prev: &Self, emit: &mut F) -> (usize, usize) {
        let mut dirty_cells = 0usize;
        let mut total_bytes = 0usize;
        let mut active_style: Option<(Color, Color, bool)> = None;
        let mut chunk = [0u8; W];

        let mut y = 0;
        while y < H {
            let mut x = 0;
            while x < W {
                if self.cells[y][x] == prev.cells[y][x] {
                    x += 1;
                    continue;
                }
                let span_start = x;
                while x < W && self.cells[y][x] != prev.cells[y][x] {
                    x += 1;
                }
                let span_end = x;
                dirty_cells += span_end - span_start;

                total_bytes += emit_cursor_move(y + 1, span_start + 1, emit);

                let mut sx = span_start;
                while sx < span_end {
                    let c = self.cells[y][sx];
                    let style = (c.fg, c.bg, c.bold);
                    if active_style != Some(style) {
                        total_bytes += emit_sgr(c.fg, c.bg, c.bold, emit);
                        active_style = Some(style);
                    }
                    let run_start = sx;
                    while sx < span_end {
                        let next = self.cells[y][sx];
                        if (next.fg, next.bg, next.bold) != style {
                            break;
                        }
                        chunk[sx - run_start] = sanitize_byte(next.ch);
                        sx += 1;
                    }
                    let run_len = sx - run_start;
                    emit(&chunk[..run_len]);
                    total_bytes += run_len;
                }
            }
            y += 1;
        }

        if dirty_cells > 0 {
            let reset = b"\x1b[0m";
            emit(reset);
            total_bytes += reset.len();
        }
        (dirty_cells, total_bytes)
    }
}

fn push_dec(buf: &mut [u8], pos: &mut usize, mut n: usize) {
    let mut tmp = [0u8; 20];
    let mut i = tmp.len();
    loop {
        i -= 1;
        tmp[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    let slice = &tmp[i..];
    buf[*pos..*pos + slice.len()].copy_from_slice(slice);
    *pos += slice.len();
}

fn emit_cursor_move<F: FnMut(&[u8])>(row1: usize, col1: usize, emit: &mut F) -> usize {
    let mut buf = [0u8; 24];
    buf[0] = 0x1b;
    buf[1] = b'[';
    let mut pos = 2;
    push_dec(&mut buf, &mut pos, row1);
    buf[pos] = b';';
    pos += 1;
    push_dec(&mut buf, &mut pos, col1);
    buf[pos] = b'H';
    pos += 1;
    emit(&buf[..pos]);
    pos
}

fn emit_sgr<F: FnMut(&[u8])>(fg: Color, bg: Color, bold: bool, emit: &mut F) -> usize {
    let mut buf = [0u8; 24];
    buf[0] = 0x1b;
    buf[1] = b'[';
    buf[2] = b'0';
    let mut pos = 3;
    if bold {
        buf[pos] = b';';
        buf[pos + 1] = b'1';
        pos += 2;
    }
    if fg != Color::Default {
        buf[pos] = b';';
        pos += 1;
        push_dec(&mut buf, &mut pos, fg.fg_code() as usize);
    }
    if bg != Color::Default {
        buf[pos] = b';';
        pos += 1;
        push_dec(&mut buf, &mut pos, bg.bg_code() as usize);
    }
    buf[pos] = b'm';
    pos += 1;
    emit(&buf[..pos]);
    pos
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    #[test]
    fn bounds_clipping_and_control_byte_sanitization_prevent_escape_injection() {
        let mut fb: FrameBuffer<16, 4> = FrameBuffer::new();
        assert_eq!(core::mem::size_of::<Cell>(), 4);
        assert_eq!(core::mem::size_of::<FrameBuffer<80, 24>>(), 80 * 24 * 4);

        // OOB writes and reads never panic.
        fb.set_cell(16, 0, Cell::new(b'X', Color::Red, Color::Default, false));
        fb.set_cell(0, 4, Cell::new(b'X', Color::Red, Color::Default, false));
        fb.set_cell(usize::MAX, usize::MAX, Cell::BLANK);
        assert_eq!(fb.get_cell(16, 0), None);
        assert_eq!(fb.get_cell(0, 4), None);

        // Untrusted input containing raw ESC / CSI / NUL / CR / DEL / high bytes.
        let hostile = b"ok\x1b[31m\x00\r\n\x7f\xfeEND";
        fb.draw_text(0, 0, 16, hostile, Color::Green, Color::Default, false);
        for x in 0..16 {
            let ch = fb.get_cell(x, 0).unwrap().ch;
            assert!(
                (0x20..0x7f).contains(&ch),
                "non-printable byte 0x{ch:02x} escaped at col {x}"
            );
        }
        // Directly setting raw ESC cell is also sanitized.
        fb.set_cell(0, 1, Cell { ch: 0x1b, fg: Color::White, bg: Color::Black, bold: false });
        assert_eq!(fb.get_cell(0, 1).unwrap().ch, b' ');

        // Plain render contains zero ESC bytes and clips cleanly to width.
        let mut plain = Vec::new();
        let written = fb.render_plain(&mut |chunk| plain.extend_from_slice(chunk));
        assert_eq!(written, plain.len());
        assert!(!plain.contains(&0x1b));
        assert!(plain.starts_with(b"ok [31m     END\n"));
        assert_eq!(plain.iter().filter(|&&b| b == b'\n').count(), 4);

        // OOB draw_text / draw_box / draw_bar clip safely without panic.
        fb.draw_text(14, 2, 10, b"ABCDEF", Color::White, Color::Default, true);
        assert_eq!(fb.get_cell(14, 2).unwrap().ch, b'A');
        assert_eq!(fb.get_cell(15, 2).unwrap().ch, b'B');
        fb.draw_box(Rect { x: 12, y: 1, w: 10, h: 10 }, b"clip", Color::Cyan, Color::Default);
        fb.draw_box(Rect { x: usize::MAX - 2, y: 0, w: 8, h: 4 }, b"ovf", Color::Cyan, Color::Default);
        fb.draw_bar(14, 3, 10, 5, 10, Color::Yellow, Color::Default);
    }

    #[test]
    fn draw_box_and_draw_bar_handle_edge_ratios_and_titles() {
        let mut fb: FrameBuffer<20, 6> = FrameBuffer::new();
        fb.draw_box(Rect { x: 0, y: 0, w: 20, h: 6 }, b"WS\x1b[2J", Color::Cyan, Color::Default);

        // Bars: 0/0, 50%, 100%, overflow clamp.
        fb.draw_bar(2, 1, 10, 0, 0, Color::Green, Color::Default);
        fb.draw_bar(2, 2, 10, 5, 10, Color::Green, Color::Default);
        fb.draw_bar(2, 3, 10, 10, 10, Color::Green, Color::Default);
        fb.draw_bar(2, 4, 10, 999, 10, Color::Green, Color::Default);

        let mut plain = Vec::new();
        fb.render_plain(&mut |s| plain.extend_from_slice(s));
        let text = core::str::from_utf8(&plain).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 6);
        assert_eq!(lines[0], "+ WS [2J ----------+");
        assert_eq!(lines[1], "| [........]       |");
        assert_eq!(lines[2], "| [####....]       |");
        assert_eq!(lines[3], "| [########]       |");
        assert_eq!(lines[4], "| [########]       |");
        assert_eq!(lines[5], "+------------------+");
    }

    #[test]
    fn diff_render_emits_zero_on_identical_and_only_dirty_spans_on_mutation() {
        let mut prev: FrameBuffer<DEFAULT_COLS, DEFAULT_ROWS> = FrameBuffer::new();
        prev.draw_box(
            Rect { x: 0, y: 0, w: DEFAULT_COLS, h: 3 },
            b"Monitor",
            Color::Cyan,
            Color::Default,
        );
        prev.draw_text(2, 1, 40, b"ticks=1000 ws0 RUN", Color::White, Color::Default, false);

        let mut curr = prev.clone();
        let mut out = Vec::new();
        assert_eq!(curr.diff_render(&prev, &mut |s| out.extend_from_slice(s)), (0, 0));
        assert!(out.is_empty());

        // Plain render always emits exact 24 lines.
        let mut plain = Vec::new();
        curr.render_plain(&mut |s| plain.extend_from_slice(s));
        assert_eq!(plain.iter().filter(|&&b| b == b'\n').count(), DEFAULT_ROWS);

        // Full ANSI render size baseline.
        let mut full_ansi = Vec::new();
        let full_bytes = curr.render_ansi(&mut |s| full_ansi.extend_from_slice(s));
        assert_eq!(full_bytes, full_ansi.len());
        assert!(full_ansi.starts_with(b"\x1b[2J\x1b[H"));
        assert!(full_ansi.ends_with(b"\x1b[0m\n"));

        // Mutate only 4 digits of ticks ("1000" -> "2500" -> 2 changed cells: '2', '5').
        curr.draw_text(8, 1, 4, b"2500", Color::Yellow, Color::Default, true);
        let mut diff_out = Vec::new();
        let (dirty, diff_bytes) = curr.diff_render(&prev, &mut |s| diff_out.extend_from_slice(s));
        assert_eq!(dirty, 4); // style changed on all 4 cells (Yellow+bold vs White)!
        assert_eq!(diff_bytes, diff_out.len());
        assert!(
            diff_bytes < full_bytes / 3,
            "diff_bytes={diff_bytes} should be much smaller than full_bytes={full_bytes}"
        );
        let diff_str = core::str::from_utf8(&diff_out).unwrap();
        assert!(diff_str.contains("\x1b[2;9H"), "expected 1-based cursor move to row 2 col 9: {diff_str:?}");
        assert!(diff_str.contains("2500"));
        assert!(diff_str.ends_with("\x1b[0m"));
    }

    #[test]
    fn render_ansi_fullscreen_positions_every_row_without_newlines() {
        let mut fb: FrameBuffer<DEFAULT_COLS, DEFAULT_ROWS> = FrameBuffer::new();
        fb.draw_box(
            Rect { x: 0, y: 0, w: DEFAULT_COLS, h: 3 },
            b"ScriptOS top",
            Color::Cyan,
            Color::Default,
        );
        fb.draw_text(1, 23, 78, b"q:quit  s:sort", Color::Cyan, Color::Default, false);

        let mut out = Vec::new();
        let written = fb.render_ansi_fullscreen(&mut |s| out.extend_from_slice(s));
        assert_eq!(written, out.len());
        assert!(out.starts_with(b"\x1b[2J\x1b[0m\x1b[1;1H"));
        assert!(out.ends_with(b"\x1b[0m"));
        assert!(!out.contains(&b'\n'), "fullscreen ANSI render must never emit newlines");
        let text = core::str::from_utf8(&out).unwrap();
        assert!(text.contains("\x1b[1;1H"));
        assert!(text.contains("\x1b[24;1H"));
        assert!(text.contains("ScriptOS top"));
        assert!(text.contains("q:quit  s:sort"));
    }
}
