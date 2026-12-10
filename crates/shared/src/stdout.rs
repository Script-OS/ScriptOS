//! Shell 16 KiB（4 页）标准输出捕获区：首 8 字节为 `(len, truncated)`，其后为 16,376 字节输出正文。

pub const CAPTURE: u32 = 1;
pub const PAGES: usize = 4;
pub const CAPACITY: usize = PAGES * 4096 - 8;
pub const NATIVE_VA: usize = 0x4003_0000;
pub const STARTUP_FLAGS_OFF: usize = super::startup::SIZE;
pub const WASM_BLOCK_OFF: usize = super::startup::WASM_BLOCK_OFF + 0x1000;

#[repr(C)]
pub struct Output {
    pub len: u32,
    pub truncated: u32,
    pub bytes: [u8; CAPACITY],
}

const _: () = {
    assert!(PAGES == 4);
    assert!(CAPACITY == 16_376);
    assert!(core::mem::size_of::<Output>() == PAGES * 4096);
    assert!(core::mem::offset_of!(Output, len) == 0);
    assert!(core::mem::offset_of!(Output, truncated) == 4);
    assert!(core::mem::offset_of!(Output, bytes) == 8);
    assert!(NATIVE_VA % 4096 == 0);
    assert!(NATIVE_VA >= super::stdin::NATIVE_VA + super::stdin::CAPACITY);
    assert!(NATIVE_VA + PAGES * 4096 <= super::USER_STACK_GUARD_VA);
};

impl Output {
    pub fn reset(&mut self) {
        self.len = 0;
        self.truncated = 0;
    }

    pub fn append(&mut self, data: &[u8]) -> usize {
        let pos = (self.len as usize).min(CAPACITY);
        let avail = CAPACITY - pos;
        let copied = avail.min(data.len());
        if copied > 0 {
            self.bytes[pos..pos + copied].copy_from_slice(&data[..copied]);
            self.len = (pos + copied) as u32;
        }
        if copied < data.len() {
            self.truncated = 1;
        }
        copied
    }

    pub fn was_truncated(&self) -> bool {
        self.truncated != 0
    }

    pub fn as_bytes(&self) -> &[u8] {
        let n = (self.len as usize).min(CAPACITY);
        &self.bytes[..n]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_fills_16k_and_marks_truncation_only_on_overflow() {
        let mut out = Output {
            len: 0,
            truncated: 0,
            bytes: [0; CAPACITY],
        };
        assert_eq!(CAPACITY, 16_376);
        assert_eq!(core::mem::size_of::<Output>(), 16_384);
        assert!(!out.was_truncated());

        assert_eq!(out.append(b"X"), 1);
        assert!(!out.was_truncated());

        // Exact fill to CAPACITY must NOT mark truncated.
        let fill = [b'y'; CAPACITY - 1];
        assert_eq!(out.append(&fill), CAPACITY - 1);
        assert_eq!(out.len as usize, CAPACITY);
        assert!(!out.was_truncated());
        assert_eq!(out.as_bytes().len(), CAPACITY);
        assert_eq!(out.bytes[0], b'X');
        assert!(out.bytes[1..].iter().all(|&b| b == b'y'));

        // Appending 0 bytes at capacity does NOT mark truncated.
        assert_eq!(out.append(b""), 0);
        assert!(!out.was_truncated());

        // Any extra byte past CAPACITY marks truncated without overwriting.
        assert_eq!(out.append(b"Z"), 0);
        assert!(out.was_truncated());
        assert_eq!(out.len as usize, CAPACITY);
        assert_eq!(out.bytes[CAPACITY - 1], b'y');

        // reset() clears both len and truncated.
        out.reset();
        assert_eq!(out.len, 0);
        assert!(!out.was_truncated());
        assert!(out.as_bytes().is_empty());
    }

    #[test]
    fn single_oversized_write_copies_prefix_and_sets_truncated() {
        let mut out = Output {
            len: 0,
            truncated: 0,
            bytes: [0; CAPACITY],
        };
        let mut big = [b'a'; CAPACITY + 128];
        big[0] = b'S';
        big[CAPACITY - 1] = b'E';
        assert_eq!(out.append(&big), CAPACITY);
        assert!(out.was_truncated());
        assert_eq!(out.bytes[0], b'S');
        assert_eq!(out.bytes[CAPACITY - 1], b'E');
    }
}
