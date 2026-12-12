//! `ws_env` —— `ADR-T1 (D116/D103)` 轻量三层版本化环境变量编解码与合并器。
//!
//! 三层结构（零堆分配、纯 `no_std`、主机与 `riscv64` 共用）：
//! 1. **Layer 1 (`Workspace Base`)**：以受保护元数据 `/pkg/@env`（`SENV` 线格式，带单调递增
//!    `revision: u32` CAS 版本号）随 Lore 分支树持久化，自动参与 `snapshot`、`rollback`、
//!    `lore fork` 与冷重启恢复，不可通过普通 `/data` 或 `/pkg` 文件路径伪造或绕过；
//! 2. **Layer 2 (`Session Overlay`)**：Shell 会话内存增量（`overlay_set` 覆盖集 + `tombstones`
//!    删除墓碑集），`export` / `unset` 仅修改当前会话而不污染 `Workspace Base`；
//! 3. **Layer 3 (`Process Read-Only Snapshot`)**：派生子进程前归并为按 ASCII 键严格升序排列的
//!    规范化 `count: u32 LE | KEY=VALUE\0...` 字节区，由 `service-pm` 写入只读启动页
//!    `startup::NATIVE_VA`（`PAGE_PERM_R`），运行期 `sos_app::var()` 零 IPC 直读。

use shared::startup::{env_get, ENV_SIZE};

/// `/pkg/@env` 持久化元数据魔数。
pub const SENV_MAGIC: [u8; 4] = *b"SENV";
/// `SENV` 头部长度：`magic(4B) + rev(4B LE) + packed_len(4B LE)`。
pub const SENV_HEADER_LEN: usize = 12;
/// `SENV` 最大总字节数（头部 + 4 KiB 规范化环境块）。
pub const SENV_MAX_BYTES: usize = SENV_HEADER_LEN + ENV_SIZE;
/// 单个环境快照允许的最大变量条数。
pub const MAX_ENV_VARS: usize = 32;
/// 未显式提交 `Workspace Base` 时的默认 `PATH`。
pub const DEFAULT_PATH: &[u8] = b"/bin:/pkg";
/// `CMD_WS_ENV_COMMIT` 强制无条件写入（跳过 CAS 版本比较）的哨兵值。
pub const ENV_REV_FORCE: u32 = u32::MAX;

/// 校验环境变量名（非空、不含 `'='` 与 `'\0'`）。
#[inline]
pub fn validate_key(key: &[u8]) -> bool {
    !key.is_empty() && !key.contains(&b'=') && !key.contains(&0)
}

/// 校验环境变量值（不含 `'\0'`）。
#[inline]
pub fn validate_val(val: &[u8]) -> bool {
    !val.contains(&0)
}

/// 写入默认 `Workspace Base`（`rev = 0`：`PATH=/bin:/pkg`），返回打包字节数。
pub fn default_base_packed(out: &mut [u8]) -> Option<usize> {
    encode_canonical(&[(b"PATH", DEFAULT_PATH)], out).ok()
}

/// 校验 `packed` 是否为严格规范化的环境变量块：
/// - 长度位于 `4..=ENV_SIZE`；
/// - `count <= MAX_ENV_VARS`；
/// - 每条均为 `KEY=VALUE\0`，键合法、值合法；
/// - 键按字节序严格递增（无重复键、顺序唯一确定）；
/// - 恰好消费完 `packed` 全部字节，无尾部残留垃圾。
pub fn validate_canonical(packed: &[u8]) -> Result<usize, ()> {
    if packed.len() < 4 || packed.len() > ENV_SIZE {
        return Err(());
    }
    let count = u32::from_le_bytes([packed[0], packed[1], packed[2], packed[3]]) as usize;
    if count > MAX_ENV_VARS {
        return Err(());
    }
    let mut cursor = 4usize;
    let mut prev_key: Option<&[u8]> = None;
    for _ in 0..count {
        let rem = packed.get(cursor..).ok_or(())?;
        let nul = rem.iter().position(|&b| b == 0).ok_or(())?;
        let entry = &rem[..nul];
        let eq = entry.iter().position(|&b| b == b'=').ok_or(())?;
        let key = &entry[..eq];
        let val = &entry[eq + 1..];
        if !validate_key(key) || !validate_val(val) {
            return Err(());
        }
        if let Some(prev) = prev_key {
            if prev >= key {
                return Err(());
            }
        }
        prev_key = Some(key);
        cursor += nul + 1;
    }
    if cursor != packed.len() {
        return Err(());
    }
    Ok(count)
}

/// 将任意顺序的 `(key, val)` 切片按 ASCII 键升序编码为规范化环境块（拒绝非法或重复键）。
pub fn encode_canonical(pairs: &[(&[u8], &[u8])], out: &mut [u8]) -> Result<usize, ()> {
    if pairs.len() > MAX_ENV_VARS {
        return Err(());
    }
    let cap = out.len().min(ENV_SIZE);
    if cap < 4 {
        return Err(());
    }
    let mut order = [0usize; MAX_ENV_VARS];
    for (i, &(k, v)) in pairs.iter().enumerate() {
        if !validate_key(k) || !validate_val(v) {
            return Err(());
        }
        order[i] = i;
    }
    // 栈上插入排序并检测重复键。
    for i in 1..pairs.len() {
        let mut j = i;
        while j > 0 && pairs[order[j - 1]].0 > pairs[order[j]].0 {
            order.swap(j - 1, j);
            j -= 1;
        }
    }
    for i in 1..pairs.len() {
        if pairs[order[i - 1]].0 == pairs[order[i]].0 {
            return Err(());
        }
    }
    let mut total = 4usize;
    for &idx in &order[..pairs.len()] {
        let (k, v) = pairs[idx];
        total = total
            .checked_add(k.len())
            .and_then(|n| n.checked_add(1))
            .and_then(|n| n.checked_add(v.len()))
            .and_then(|n| n.checked_add(1))
            .ok_or(())?;
    }
    if total > cap {
        return Err(());
    }
    out[..4].copy_from_slice(&(pairs.len() as u32).to_le_bytes());
    let mut pos = 4usize;
    for &idx in &order[..pairs.len()] {
        let (k, v) = pairs[idx];
        out[pos..pos + k.len()].copy_from_slice(k);
        pos += k.len();
        out[pos] = b'=';
        pos += 1;
        out[pos..pos + v.len()].copy_from_slice(v);
        pos += v.len();
        out[pos] = 0;
        pos += 1;
    }
    Ok(pos)
}

/// 零分配遍历打包环境块中的 `(key, val)` 条目。
pub struct PackedEnvIter<'a> {
    bytes: &'a [u8],
    cursor: usize,
    remaining: usize,
}

impl<'a> Iterator for PackedEnvIter<'a> {
    type Item = (&'a [u8], &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 || self.cursor >= self.bytes.len() {
            return None;
        }
        let rem = &self.bytes[self.cursor..];
        let nul = rem.iter().position(|&b| b == 0)?;
        let entry = &rem[..nul];
        self.cursor += nul + 1;
        self.remaining -= 1;
        let eq = entry.iter().position(|&b| b == b'=')?;
        Some((&entry[..eq], &entry[eq + 1..]))
    }
}

/// 创建打包环境块迭代器（损坏头部时安全返回空迭代器）。
pub fn iter_packed(packed: &[u8]) -> PackedEnvIter<'_> {
    if packed.len() < 4 {
        return PackedEnvIter {
            bytes: &[],
            cursor: 0,
            remaining: 0,
        };
    }
    let count = u32::from_le_bytes([packed[0], packed[1], packed[2], packed[3]]) as usize;
    PackedEnvIter {
        bytes: packed,
        cursor: 4,
        remaining: count.min(MAX_ENV_VARS),
    }
}

/// 在规范化环境块上写入或覆写单个 `key=val`，保持严格 ASCII 键升序写回 `packed`。
pub fn canonical_set(
    packed: &mut [u8],
    plen: usize,
    key: &[u8],
    val: &[u8],
) -> Result<usize, ()> {
    if !validate_key(key) || !validate_val(val) {
        return Err(());
    }
    let used = plen.min(packed.len()).min(ENV_SIZE);
    let mut scratch = [0u8; ENV_SIZE];
    scratch[..used].copy_from_slice(&packed[..used]);
    let mut pairs = [(&[][..], &[][..]); MAX_ENV_VARS];
    let mut n = 0usize;
    let mut replaced = false;
    for (k, v) in iter_packed(&scratch[..used]) {
        if k == key {
            if n >= MAX_ENV_VARS {
                return Err(());
            }
            pairs[n] = (key, val);
            n += 1;
            replaced = true;
        } else {
            if n >= MAX_ENV_VARS {
                return Err(());
            }
            pairs[n] = (k, v);
            n += 1;
        }
    }
    if !replaced {
        if n >= MAX_ENV_VARS {
            return Err(());
        }
        pairs[n] = (key, val);
        n += 1;
    }
    encode_canonical(&pairs[..n], packed)
}

/// 从规范化环境块删除 `key`，返回 `(new_len, removed)`。
pub fn canonical_unset(packed: &mut [u8], plen: usize, key: &[u8]) -> Result<(usize, bool), ()> {
    if !validate_key(key) {
        return Err(());
    }
    let used = plen.min(packed.len()).min(ENV_SIZE);
    let mut scratch = [0u8; ENV_SIZE];
    scratch[..used].copy_from_slice(&packed[..used]);
    let mut pairs = [(&[][..], &[][..]); MAX_ENV_VARS];
    let mut n = 0usize;
    let mut removed = false;
    for (k, v) in iter_packed(&scratch[..used]) {
        if k == key {
            removed = true;
        } else if n < MAX_ENV_VARS {
            pairs[n] = (k, v);
            n += 1;
        }
    }
    let new_len = encode_canonical(&pairs[..n], packed)?;
    Ok((new_len, removed))
}

/// 三层环境归并（`Workspace Base ⊕ Session Overlay (set + tombstones) -> Canonical Snapshot`）：
/// 1. 保留 `base_packed` 中未被 `tombstones_packed` 遮蔽且未被 `overlay_set_packed` 覆写的条目；
/// 2. 并入 `overlay_set_packed` 中的全部新增/覆写条目；
/// 3. 输出严格按 ASCII 键升序排列的规范化环境块。
pub fn merge_three_tier(
    base_packed: &[u8],
    overlay_set_packed: &[u8],
    tombstones_packed: &[u8],
    out: &mut [u8],
) -> Result<usize, ()> {
    let mut pairs = [(&[][..], &[][..]); MAX_ENV_VARS];
    let mut n = 0usize;
    for (k, v) in iter_packed(base_packed) {
        if env_get(tombstones_packed, k).is_some() || env_get(overlay_set_packed, k).is_some() {
            continue;
        }
        if n >= MAX_ENV_VARS {
            return Err(());
        }
        pairs[n] = (k, v);
        n += 1;
    }
    for (k, v) in iter_packed(overlay_set_packed) {
        if n >= MAX_ENV_VARS {
            return Err(());
        }
        pairs[n] = (k, v);
        n += 1;
    }
    encode_canonical(&pairs[..n], out)
}

/// 当 `Workspace Base` 刷新（如 `env commit` 或 `rollback`）后，清理 `Session Overlay` 中与新基线完全一致的冗余项：
/// - 若 `overlay_set` 中的 `(k, v)` 与新 `base` 完全相同，移除该覆盖项；
/// - 若 `tombstones` 中的 `k` 在新 `base` 中本就不存在，移除该墓碑项。
/// 返回 `(new_overlay_set_len, new_tombstones_len)`。
pub fn prune_overlay_against_base(
    base_packed: &[u8],
    overlay_set: &mut [u8],
    overlay_set_len: usize,
    tombstones: &mut [u8],
    tombstones_len: usize,
) -> (usize, usize) {
    let mut scratch = [0u8; ENV_SIZE];
    let set_used = overlay_set_len.min(overlay_set.len()).min(ENV_SIZE);
    scratch[..set_used].copy_from_slice(&overlay_set[..set_used]);
    let mut set_pairs = [(&[][..], &[][..]); MAX_ENV_VARS];
    let mut set_n = 0usize;
    for (k, v) in iter_packed(&scratch[..set_used]) {
        if env_get(base_packed, k) != Some(v) && set_n < MAX_ENV_VARS {
            set_pairs[set_n] = (k, v);
            set_n += 1;
        }
    }
    let new_set_len = encode_canonical(&set_pairs[..set_n], overlay_set).unwrap_or(4);

    let tomb_used = tombstones_len.min(tombstones.len()).min(ENV_SIZE);
    scratch[..tomb_used].copy_from_slice(&tombstones[..tomb_used]);
    let mut tomb_pairs = [(&[][..], &[][..]); MAX_ENV_VARS];
    let mut tomb_n = 0usize;
    for (k, _) in iter_packed(&scratch[..tomb_used]) {
        if env_get(base_packed, k).is_some() && tomb_n < MAX_ENV_VARS {
            tomb_pairs[tomb_n] = (k, b"");
            tomb_n += 1;
        }
    }
    let new_tomb_len = encode_canonical(&tomb_pairs[..tomb_n], tombstones).unwrap_or(4);
    (new_set_len, new_tomb_len)
}

/// 编码持久化 `/pkg/@env` `SENV` 元数据对象（要求输入 `packed` 已通过规范化校验）。
pub fn encode_senv(rev: u32, packed: &[u8], out: &mut [u8]) -> Result<usize, ()> {
    let _ = validate_canonical(packed)?;
    let total = SENV_HEADER_LEN.checked_add(packed.len()).ok_or(())?;
    if total > out.len() || total > SENV_MAX_BYTES {
        return Err(());
    }
    out[0..4].copy_from_slice(&SENV_MAGIC);
    out[4..8].copy_from_slice(&rev.to_le_bytes());
    out[8..12].copy_from_slice(&(packed.len() as u32).to_le_bytes());
    out[12..total].copy_from_slice(packed);
    Ok(total)
}

/// 解码并校验 `/pkg/@env` `SENV` 元数据对象，返回 `(rev, canonical_packed_slice)`。
pub fn decode_senv(blob: &[u8]) -> Result<(u32, &[u8]), ()> {
    if blob.len() < SENV_HEADER_LEN + 4 || blob.len() > SENV_MAX_BYTES {
        return Err(());
    }
    if blob[0..4] != SENV_MAGIC {
        return Err(());
    }
    let rev = u32::from_le_bytes([blob[4], blob[5], blob[6], blob[7]]);
    let plen = u32::from_le_bytes([blob[8], blob[9], blob[10], blob[11]]) as usize;
    if SENV_HEADER_LEN + plen != blob.len() {
        return Err(());
    }
    let packed = &blob[SENV_HEADER_LEN..];
    let _ = validate_canonical(packed)?;
    Ok((rev, packed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_sort_validation_and_senv_roundtrip() {
        let mut packed = [0u8; 256];
        let len = encode_canonical(
            &[
                (b"Z_VAR", b"last"),
                (b"PATH", b"/bin:/pkg"),
                (b"API_HOST", b"gateway.sos"),
            ],
            &mut packed,
        )
        .unwrap();
        assert_eq!(validate_canonical(&packed[..len]), Ok(3));
        let keys: [&[u8]; 3] = [
            iter_packed(&packed[..len]).nth(0).unwrap().0,
            iter_packed(&packed[..len]).nth(1).unwrap().0,
            iter_packed(&packed[..len]).nth(2).unwrap().0,
        ];
        assert_eq!(keys, [&b"API_HOST"[..], b"PATH", b"Z_VAR"]);

        // Reject duplicate keys, empty key, '=' in key, NUL in key/val.
        assert!(encode_canonical(&[(b"A", b"1"), (b"A", b"2")], &mut packed).is_err());
        assert!(encode_canonical(&[(b"", b"1")], &mut packed).is_err());
        assert!(encode_canonical(&[(b"A=B", b"1")], &mut packed).is_err());
        assert!(encode_canonical(&[(b"A\0B", b"1")], &mut packed).is_err());
        assert!(encode_canonical(&[(b"A", b"1\02")], &mut packed).is_err());

        // Reject unsorted raw packed buffer in validate_canonical.
        let mut unsorted = [0u8; 64];
        unsorted[0..4].copy_from_slice(&2u32.to_le_bytes());
        unsorted[4..12].copy_from_slice(b"B=1\0A=2\0");
        assert!(validate_canonical(&unsorted[..12]).is_err());

        // SENV wire roundtrip + corruption rejection.
        let mut blob = [0u8; 256];
        let blen = encode_senv(7, &packed[..len], &mut blob).unwrap();
        let (rev, dec) = decode_senv(&blob[..blen]).unwrap();
        assert_eq!(rev, 7);
        assert_eq!(dec, &packed[..len]);

        assert!(decode_senv(&blob[..blen - 1]).is_err());
        blob[0] = b'X';
        assert!(decode_senv(&blob[..blen]).is_err());
    }

    #[test]
    fn three_tier_merge_tombstone_masking_and_base_prune() {
        let mut base = [0u8; 256];
        let blen = encode_canonical(
            &[(b"PATH", b"/bin:/pkg"), (b"MODE", b"dev"), (b"DROP", b"1")],
            &mut base,
        )
        .unwrap();

        let mut overlay_set = [0u8; 256];
        let mut slen = encode_canonical(&[], &mut overlay_set).unwrap();
        let mut tomb = [0u8; 256];
        let mut tlen = encode_canonical(&[], &mut tomb).unwrap();

        // Session export overrides MODE and adds NEW_KEY; session unset masks DROP via tombstone.
        slen = canonical_set(&mut overlay_set, slen, b"MODE", b"staging").unwrap();
        slen = canonical_set(&mut overlay_set, slen, b"NEW_KEY", b"42").unwrap();
        tlen = canonical_set(&mut tomb, tlen, b"DROP", b"").unwrap();

        let mut eff = [0u8; 256];
        let elen =
            merge_three_tier(&base[..blen], &overlay_set[..slen], &tomb[..tlen], &mut eff).unwrap();
        assert_eq!(validate_canonical(&eff[..elen]), Ok(3));
        assert_eq!(env_get(&eff[..elen], b"PATH"), Some(&b"/bin:/pkg"[..]));
        assert_eq!(env_get(&eff[..elen], b"MODE"), Some(&b"staging"[..]));
        assert_eq!(env_get(&eff[..elen], b"NEW_KEY"), Some(&b"42"[..]));
        assert_eq!(env_get(&eff[..elen], b"DROP"), None);
        // Base remains completely unmutated!
        assert_eq!(env_get(&base[..blen], b"MODE"), Some(&b"dev"[..]));
        assert_eq!(env_get(&base[..blen], b"DROP"), Some(&b"1"[..]));

        // Promoting effective env to new Base prunes Session Overlay back to zero diff!
        let (p_slen, p_tlen) = prune_overlay_against_base(
            &eff[..elen],
            &mut overlay_set,
            slen,
            &mut tomb,
            tlen,
        );
        assert_eq!(iter_packed(&overlay_set[..p_slen]).count(), 0);
        assert_eq!(iter_packed(&tomb[..p_tlen]).count(), 0);
    }
}
