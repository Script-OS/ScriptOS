//! Shell 捕获页的开头是有效字节数，后面是输出前缀。

pub const CAPTURE: u32 = 1;
pub const CAPACITY: usize = 2048;
pub const NATIVE_VA: usize = super::startup::NATIVE_VA - 0x1000;
pub const STARTUP_FLAGS_OFF: usize = super::startup::SIZE;
pub const WASM_BLOCK_OFF: usize = super::startup::WASM_BLOCK_OFF + 0x1000;

#[repr(C)]
pub struct Output {
    pub len: u32,
    pub bytes: [u8; CAPACITY],
}

impl Output {
    pub fn append(&mut self, bytes: &[u8]) {
        let pos = self.len as usize;
        if let Some(tail) = self.bytes.get_mut(pos..) {
            let n = tail.len().min(bytes.len());
            tail[..n].copy_from_slice(&bytes[..n]);
            self.len += n as u32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_keeps_the_first_bytes_across_writes() {
        let mut out = Output {
            len: 0,
            bytes: [0; CAPACITY],
        };
        out.append(b"X");
        out.append(&[b'y'; CAPACITY]);
        out.append(b"Z");
        assert_eq!(out.len as usize, CAPACITY);
        assert_eq!(out.bytes[0], b'X');
        assert!(out.bytes[1..].iter().all(|&b| b == b'y'));
    }
}
