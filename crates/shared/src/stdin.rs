//! 前台应用的只读标准输入快照。

pub const PRESENT: u32 = 1 << 1;
pub const BLOCK_OFF: usize = 0x8_0000;
pub const NATIVE_VA: usize = super::startup::NATIVE_VA + 0x1000;
pub const STARTUP_LEN_OFF: usize = super::stdout::STARTUP_FLAGS_OFF + size_of::<u32>();
pub const CAPACITY: usize = super::app_fs::CAPACITY;

const _: () = {
    assert!(PRESENT != 0);
    assert!((PRESENT & super::stdout::CAPTURE) == 0);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn present_flag_is_distinct_from_stdout_capture() {
        assert_ne!(PRESENT, 0);
        assert_eq!(PRESENT & crate::stdout::CAPTURE, 0);
        assert_eq!(PRESENT | crate::stdout::CAPTURE, 0b11);
    }
}
