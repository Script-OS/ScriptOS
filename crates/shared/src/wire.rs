//! 唯一的 wire 编解码与摘要哨兵判定 helper。
//!
//! 本模块收敛原先散布在各编解码文件中的 LE 定宽整数读写副本，以及
//! “摘要是否全零 / 摘要相等”的诊断判定。所有函数只依赖 `core`。
//!
//! 注意：[`digest_is_zero`]、[`all_zero`] 与 [`digest_equal`] 都是**非常数
//! 时间**比较，只适用于诊断与哨兵判断（例如“摘要未设置”的零值判定），
//! 不做认证性比较，不得用于对抗性输入的秘密比对。

/// 以 LE 读出 `b[o..o + 2]` 的 `u16`；越界直接 panic（等价原副本的
/// `try_into().unwrap()` 语义）。
pub fn read_u16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap())
}

/// 以 LE 读出 `b[o..o + 4]` 的 `u32`；越界直接 panic。
pub fn read_u32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

/// 以 LE 读出 `b[o..o + 8]` 的 `u64`；越界直接 panic。
pub fn read_u64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

/// 以 LE 把 `v` 写入 `b[o..o + 2]`。
pub fn put_u16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}

/// 以 LE 把 `v` 写入 `b[o..o + 4]`。
pub fn put_u32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

/// 以 LE 把 `v` 写入 `b[o..o + 8]`。
pub fn put_u64(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 8].copy_from_slice(&v.to_le_bytes());
}

/// 既有 `u16_at` 命名副本的别名。
pub use read_u16 as u16_at;
/// 既有 `u32_at` 命名副本的别名。
pub use read_u32 as u32_at;
/// 既有 `u64_at` 命名副本的别名。
pub use read_u64 as u64_at;

/// 判定 `bytes` 是否全零（非常数时间；诊断/哨兵用途）。
pub const fn all_zero(bytes: &[u8]) -> bool {
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != 0 {
            return false;
        }
        index += 1;
    }
    true
}

/// 判定 32 字节摘要是否全零（非常数时间；诊断/哨兵用途，不做认证比较）。
pub const fn digest_is_zero(digest: &[u8; 32]) -> bool {
    all_zero(digest)
}

/// 判定两个 32 字节摘要是否相等（非常数时间；不做认证比较）。
pub const fn digest_equal(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut index = 0;
    while index < a.len() {
        if a[index] != b[index] {
            return false;
        }
        index += 1;
    }
    true
}
