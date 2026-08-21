//! FastCDC 语义自研分块器（D35 修订：自研替代 fastcdc crate——后者全部 crates.io
//! 版本（0.1.0–4.0.1）无 `#![no_std]`，riscv64gc-unknown-none-elf 无法构建，实测
//! 2026-08-14，见 `docs/roadmap/plan.md` Task E）。
//!
//! 规格溯源：
//! - gear 滚动哈希 + min/avg/max 切块语义：Wen Xia et al., "FastCDC: a Fast and
//!   Efficient Content-Defined Chunking Approach for Data Deduplication"
//!   (USENIX ATC'16, docs/roadmap/milestones/m1.md §3)：哈希更新 `h = (h << 1) + G[byte]`（G = 256 项随机表），
//!   达到 min 后以 `(h & mask) == 0` 判定切点，达 max 强制切块。
//! - 掩码位数选取：FastCDC 2020 论文（Xia et al., "The Design of Fast Content-Defined
//!   Chunking for Data Deduplication Based Storage Systems", IEEE/ACM TOS 2020, docs/roadmap/milestones/m1.md §3.2）
//!   的 `mask_bits = log2(avg − min)`：min 16KiB + avg 64KiB → 48KiB → 16 位，
//!   期望块长 ≈ min + 2^16 = 80KiB（介于 avg 与 max 之间）。
//!
//! 语义要点：
//! - 纯函数：相同输入字节 → 相同切块边界（确定性）；
//! - 除 EOF 末块外所有块 ≥ `CHUNK_MIN`（min 门控），所有块 ≤ `CHUNK_MAX`（max 强制切）；
//!   EOF 末块可小于 min（FastCDC 原语义，尾部余量）。

/// 达到 min 后才允许掩码切点。
pub const CHUNK_MIN: usize = 16 * 1024;
/// 目标均值；掩码位数由 `avg − min` 推出（见模块注释）。
pub const CHUNK_AVG: usize = 64 * 1024;
/// 达 max 强制切块（4 × avg，FastCDC 论文的经典上限）。
pub const CHUNK_MAX: usize = 256 * 1024;

/// 掩码位数 = ceil_log2(avg − min) = log2(64KiB − 16KiB = 48KiB) = 16。
const MASK_BITS: u32 = 16;
/// 切点判定掩码（低 16 位全 0 → 切）。
const GEAR_MASK: u64 = (1u64 << MASK_BITS) - 1;

/// Gear 表：256 项确定性伪随机 u64（xorshift64*，固定种子，编译期生成）。
/// FastCDC 论文对表值无特殊要求（任意足够随机的固定表即可），固定种子保证跨
/// 构建/跨平台字节级一致。
const GEAR: [u64; 256] = gear_table();

const fn gear_table() -> [u64; 256] {
    let mut table = [0u64; 256];
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15; // 固定种子（golden ratio 派生）
    let mut i = 0;
    while i < 256 {
        // xorshift64*
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        table[i] = state.wrapping_mul(0x2545_F491_4F6C_DD1D);
        i += 1;
    }
    table
}

/// 惰性切片迭代器：按 FastCDC 语义产出分块（`&[u8]` 借用原数据，零拷贝）。
pub struct Chunks<'a> {
    data: &'a [u8],
    /// 当前块起点。
    pos: usize,
}

impl<'a> Iterator for Chunks<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        if self.pos >= self.data.len() {
            return None;
        }
        let start = self.pos;
        let mut hash: u64 = 0;
        let mut i = start;
        while i < self.data.len() {
            hash = hash
                .wrapping_shl(1)
                .wrapping_add(GEAR[self.data[i] as usize]);
            let size = i - start + 1;
            if size >= CHUNK_MAX {
                // max 强制切块
                i += 1;
                self.pos = i;
                return Some(&self.data[start..i]);
            }
            if size >= CHUNK_MIN && (hash & GEAR_MASK) == 0 {
                // min 后 gear 掩码切点
                i += 1;
                self.pos = i;
                return Some(&self.data[start..i]);
            }
            i += 1;
        }
        // EOF 切点：末块可小于 min（FastCDC 原语义）
        self.pos = self.data.len();
        Some(&self.data[start..])
    }
}

/// 对 `data` 做 FastCDC 分块。
pub fn chunks(data: &[u8]) -> Chunks<'_> {
    Chunks { data, pos: 0 }
}
