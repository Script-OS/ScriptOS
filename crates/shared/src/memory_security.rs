//! Closed memory security classification shared by boot, MM, and resident claims.

/// The only memory security classes understood by ScriptOS.
///
/// This is intentionally closed: wire values outside `0` and `1`, including values with
/// high bits set, are rejected rather than being interpreted as `Ordinary`.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemorySecurityClass {
    Ordinary = 0,
    SystemSecret = 1,
}

impl MemorySecurityClass {
    pub const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::Ordinary),
            1 => Some(Self::SystemSecret),
            _ => None,
        }
    }

    pub const fn raw(self) -> u8 {
        self as u8
    }
}
