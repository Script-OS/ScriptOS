//! 32 字节内容地址（blake3 摘要的强类型包装）。

/// 32 字节内容寻址标识。
///
/// `Copy`/`Eq`/`Ord` 使其可直接作为对象存储键；`Hash`（core）支持后端以地址建映射
/// （E2b RAM 服务后端）；`Display` 输出 64 位小写十六进制。
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, core::hash::Hash)]
pub struct Hash([u8; 32]);

impl Hash {
    /// 全零地址（未提交/空指针约定值）。
    pub const ZERO: Hash = Hash([0u8; 32]);

    pub fn is_zero(&self) -> bool {
        *self == Hash::ZERO
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl From<[u8; 32]> for Hash {
    fn from(bytes: [u8; 32]) -> Self {
        Hash(bytes)
    }
}

impl From<Hash> for [u8; 32] {
    fn from(hash: Hash) -> Self {
        hash.0
    }
}

impl core::fmt::Display for Hash {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        for byte in &self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl core::fmt::Debug for Hash {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Hash({self})")
    }
}
