//! 前台应用的只读标准输入快照。

pub const BLOCK_OFF: usize = 0x8_0000;
pub const NATIVE_VA: usize = super::startup::NATIVE_VA + 0x1000;
pub const STARTUP_LEN_OFF: usize = super::stdout::STARTUP_FLAGS_OFF + size_of::<u32>();
pub const CAPACITY: usize = super::app_fs::CAPACITY;
