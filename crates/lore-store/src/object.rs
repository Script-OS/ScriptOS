//! 寻址对象模型：三种对象的域分离寻址 + 规范化编码/解析。
//!
//! 域分离（blake3 前导一字节类型前缀）防止不同类型对象的地址空间冲突
//! （例如某块字节恰等于某 manifest 字节时，二者地址仍不同）。

use alloc::vec::Vec;

use crate::hash::Hash;

/// 块对象（切块原始字节）。
pub const KIND_CHUNK: u8 = 0;
/// 内容清单对象（chunk 地址序列，即「内容」的对象形态；同内容 → 同清单 → 同地址）。
pub const KIND_MANIFEST: u8 = 1;
/// 提交对象（parents + tree 的规范化编码）。
pub const KIND_COMMIT: u8 = 2;

/// 域分离哈希：`blake3(kind_tag || data)`。
pub(crate) fn hash_tagged(kind: u8, data: &[u8]) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&[kind]);
    hasher.update(data);
    Hash::from(*hasher.finalize().as_bytes())
}

/// 按对象类型计算域分离 BLAKE3 内容地址；未知类型返回 `None`。
pub fn hash_for_kind(kind: u8, data: &[u8]) -> Option<Hash> {
    match kind {
        KIND_CHUNK | KIND_MANIFEST | KIND_COMMIT => Some(hash_tagged(kind, data)),
        _ => None,
    }
}

/// 块对象地址（公开：块级寻址是后端与 E2b 的共同语义）。
pub fn chunk_address(data: &[u8]) -> Hash {
    hash_tagged(KIND_CHUNK, data)
}

/// manifest 规范化编码：`[u32 chunk_count LE][32B chunk_addr × count]`。
pub(crate) fn manifest_bytes(chunk_addrs: &[Hash]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + 32 * chunk_addrs.len());
    out.extend_from_slice(&(chunk_addrs.len() as u32).to_le_bytes());
    for addr in chunk_addrs {
        out.extend_from_slice(addr.as_bytes());
    }
    out
}

/// manifest 解析（严格：长度与 count 字段必须自洽）。
pub(crate) fn parse_manifest(bytes: &[u8]) -> Result<Vec<Hash>, ()> {
    if bytes.len() < 4 {
        return Err(());
    }
    let count = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    if bytes.len() != 4 + 32 * count {
        return Err(());
    }
    let mut addrs = Vec::with_capacity(count);
    for i in 0..count {
        let mut raw = [0u8; 32];
        raw.copy_from_slice(&bytes[4 + 32 * i..4 + 32 * (i + 1)]);
        addrs.push(Hash::from(raw));
    }
    Ok(addrs)
}

/// 提交对象规范化编码：`[u8 parent_count][32B parent × count][32B tree]`。
/// **seq 不参与编码**——seq 是分支指针上的链位置元数据，不进入提交身份
/// （同 parents + tree 必为同一提交；跨分支同内容提交共享同一对象）。
pub(crate) fn commit_bytes(parents: &[Hash], tree: &Hash) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + 32 * parents.len() + 32);
    out.push(parents.len() as u8);
    for parent in parents {
        out.extend_from_slice(parent.as_bytes());
    }
    out.extend_from_slice(tree.as_bytes());
    out
}

/// manifest 对象地址（内容地址：同内容 → 同清单 → 同地址）。
pub(crate) fn hash_manifest(bytes: &[u8]) -> Hash {
    hash_tagged(KIND_MANIFEST, bytes)
}

/// 提交对象地址（对已编码字节的读回校验路径；与 [`commit_address`] 一致）。
pub(crate) fn hash_commit_bytes(bytes: &[u8]) -> Hash {
    hash_tagged(KIND_COMMIT, bytes)
}

/// 提交对象地址（构造路径：parents + tree 规范化编码的域分离哈希）。
pub(crate) fn commit_address(parents: &[Hash], tree: &Hash) -> Hash {
    hash_commit_bytes(&commit_bytes(parents, tree))
}

/// 提交对象解析（严格：parent_count 与长度自洽；parents 顺序保留 = 第一父优先）。
pub(crate) fn parse_commit(bytes: &[u8]) -> Result<(Vec<Hash>, Hash), ()> {
    if bytes.len() < 33 {
        return Err(());
    }
    let count = bytes[0] as usize;
    if bytes.len() != 1 + 32 * count + 32 {
        return Err(());
    }
    let mut parents = Vec::with_capacity(count);
    for i in 0..count {
        let mut raw = [0u8; 32];
        raw.copy_from_slice(&bytes[1 + 32 * i..1 + 32 * (i + 1)]);
        parents.push(Hash::from(raw));
    }
    let mut tree_raw = [0u8; 32];
    tree_raw.copy_from_slice(&bytes[1 + 32 * count..1 + 32 * count + 32]);
    Ok((parents, Hash::from(tree_raw)))
}
