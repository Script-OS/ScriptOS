//! 动态应用的启动页。PM 按原生 argv 的地址填写指针；读者在本地快照内解析偏移。

pub const NATIVE_VA: usize = 0x4001_f000;
pub const ARGV_SIZE: usize = 1024;
pub const ARG_COUNT_MAX: usize = 16;
pub const ENV_SIZE: usize = 1024;
pub const SIZE: usize = ARGV_SIZE + ENV_SIZE;
pub const WASM_BLOCK_OFF: usize = 0x3_0000;
/// 启动页内流式内核管道 ID 槽位起始偏移（紧随 `stdin::STARTUP_LEN_OFF`）：
/// `[STDIN_PIPE_OFF..+4] = stdin_pipe: u32`, `[STDOUT_PIPE_OFF..+4] = stdout_pipe: u32`（`0` = 无管道，`1..=MAX_PIPES` = 活动内核管道）。
pub const STARTUP_PIPE_OFF: usize = crate::stdin::STARTUP_LEN_OFF + size_of::<u32>();
pub const STDIN_PIPE_OFF: usize = STARTUP_PIPE_OFF;
pub const STDOUT_PIPE_OFF: usize = STARTUP_PIPE_OFF + size_of::<u32>();

const _: () = {
    assert!(STDIN_PIPE_OFF == SIZE + 8);
    assert!(STDOUT_PIPE_OFF == SIZE + 12);
    assert!(STDOUT_PIPE_OFF + size_of::<u32>() <= 4096);
};

#[inline]
pub fn arg(page: &[u8; SIZE], index: usize) -> Option<&[u8]> {
    let argv = &page[..ARGV_SIZE];
    let count = u32::from_le_bytes(argv[..4].try_into().unwrap()) as usize;
    if index >= count || count > ARG_COUNT_MAX {
        return None;
    }
    let field = 4 + index * 4;
    let address = u32::from_le_bytes(argv.get(field..field + 4)?.try_into().ok()?) as usize;
    let offset = address.checked_sub(NATIVE_VA)?;
    if offset < 4 + 4 * count {
        return None;
    }
    let value = argv.get(offset..)?;
    let end = value.iter().position(|&b| b == 0)?;
    value.get(..end)
}

/// Shell 环境编码为小端 count 和相应数量的 KEY=VALUE\0 记录。
#[inline]
pub fn env_get<'a>(packed: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    let (count, entries) = packed.split_first_chunk::<4>()?;
    for entry in entries.split(|&b| b == 0).take(u32::from_le_bytes(*count) as usize) {
        let mut fields = entry.splitn(2, |&b| b == b'=');
        if fields.next() == Some(key) {
            return fields.next();
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argv_pointers_resolve_only_inside_the_string_area() {
        let mut page = [0; SIZE];
        page[..4].copy_from_slice(&2u32.to_le_bytes());
        let start = NATIVE_VA as u32 + 12;
        page[4..8].copy_from_slice(&start.to_le_bytes());
        page[8..12].copy_from_slice(&(start + 4).to_le_bytes());
        page[12..20].copy_from_slice(b"one\0two\0");
        assert_eq!(arg(&page, 0), Some(&b"one"[..]));
        assert_eq!(arg(&page, 1), Some(&b"two"[..]));
        assert_eq!(arg(&page, usize::MAX), None);
        for address in [0, start - 1, (NATIVE_VA + ARGV_SIZE) as u32] {
            page[4..8].copy_from_slice(&address.to_le_bytes());
            assert_eq!(arg(&page, 0), None);
        }
    }

    #[test]
    fn missing_and_empty_environment_values_differ() {
        let env = b"\x02\0\0\0NAME=x=y\0EMPTY=\0OLD=old\0";
        assert_eq!(env_get(env, b"NAME"), Some(&b"x=y"[..]));
        assert_eq!(env_get(env, b"EMPTY"), Some(&b""[..]));
        assert_eq!(env_get(env, b"OLD"), None);
        assert_eq!(env_get(env, b"NAME=x"), None);
    }
}
