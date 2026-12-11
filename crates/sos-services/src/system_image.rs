//! 系统命令按 BIN_APPS 顺序存放。目录每项为小端 u32，表示文件末尾相对载荷起点的偏移。

use crate::bin_protocol::{BIN_APPS, IMAGE_CAP};

pub const CACHE_VA: usize = 0x8902_0000;
pub const CAPACITY: usize = crate::exec_protocol::EXEC_CACHE_HPA - CACHE_VA;
pub const DIRECTORY_LEN: usize = BIN_APPS.len() * size_of::<u32>();
/// `/bin/shell` 由 `service-pm` 直接从只读 `system_image` 按 4KiB W^X 装载，
/// 不经 48 KiB VFS 缓冲中转，允许镜像体积最高 96 KiB。
pub const SHELL_IMAGE_CAP: usize = 96 * 1024;

const _: () = assert!(SHELL_IMAGE_CAP > IMAGE_CAP && SHELL_IMAGE_CAP < CAPACITY);
const _: () = assert!(
    crate::shell_protocol::WORKSPACE_INIT_VA + 8 + 2 * crate::vfs_protocol::FS_CONTENT_MAX
        <= CACHE_VA
);

/// 返回 `/bin/<name>` 允许的最大镜像字节数（`"shell"` 为 96 KiB，其余普通命令仍为 48,640 B）。
pub const fn app_image_cap(name: &str) -> usize {
    if matches!(name.as_bytes(), b"shell") {
        SHELL_IMAGE_CAP
    } else {
        IMAGE_CAP
    }
}

#[derive(Clone, Copy)]
pub struct Image<'a> {
    directory: &'a [u8],
    payload: &'a [u8],
}

fn end_offset(directory: &[u8], index: usize) -> usize {
    let offset = index * 4;
    u32::from_le_bytes(directory[offset..offset + 4].try_into().unwrap()) as usize
}

impl<'a> Image<'a> {
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        if bytes.len() > CAPACITY {
            return None;
        }
        let (directory, payload) = bytes.split_at_checked(DIRECTORY_LEN)?;
        let mut start = 0;
        for (index, app) in BIN_APPS.iter().enumerate() {
            let end = end_offset(directory, index);
            let cap = app_image_cap(app.name);
            if !(1..=cap).contains(&end.checked_sub(start)?) {
                return None;
            }
            start = end;
        }
        (start == payload.len()).then_some(Self { directory, payload })
    }

    pub fn file(&self, index: usize) -> Option<&'a [u8]> {
        if index >= BIN_APPS.len() {
            return None;
        }
        let start = index
            .checked_sub(1)
            .map_or(0, |prev| end_offset(self.directory, prev));
        Some(&self.payload[start..end_offset(self.directory, index)])
    }

    pub fn find(&self, name: &str) -> Option<&'a [u8]> {
        let index = BIN_APPS.iter().position(|app| app.name == name)?;
        self.file(index)
    }

    pub fn total_bytes(&self) -> usize {
        self.directory.len() + self.payload.len()
    }
}

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
pub fn boot_image() -> Option<Image<'static>> {
    // A、B 的 G/VS 页表将本槽只读映射至相同地址；末项给出 QEMU 装入的载荷总长。
    let window = unsafe { core::slice::from_raw_parts(CACHE_VA as *const u8, CAPACITY) };
    let size = DIRECTORY_LEN.checked_add(end_offset(window, BIN_APPS.len() - 1))?;
    Image::parse(window.get(..size)?)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{vec, vec::Vec};

    fn one_byte_files() -> Vec<u8> {
        let mut bytes = Vec::new();
        for end in 1..=BIN_APPS.len() as u32 {
            bytes.extend_from_slice(&end.to_le_bytes());
        }
        bytes.extend(0..BIN_APPS.len() as u8);
        bytes
    }

    #[test]
    fn returns_exact_file_bytes_for_each_slot() {
        let bytes = one_byte_files();
        let image = Image::parse(&bytes).unwrap();
        for index in 0..BIN_APPS.len() {
            assert_eq!(
                image.file(index),
                Some(&bytes[DIRECTORY_LEN + index..][..1])
            );
        }
        assert_eq!(image.file(usize::MAX), None);
    }

    #[test]
    fn rejects_malformed_directory_and_payload_lengths() {
        let bytes = one_byte_files();
        assert!(Image::parse(&bytes[..DIRECTORY_LEN - 1]).is_none());
        assert!(Image::parse(&bytes[..bytes.len() - 1]).is_none());
        let mut extra = bytes.clone();
        extra.push(0);
        assert!(Image::parse(&extra).is_none());
        for end in [0u32, 1, u32::MAX] {
            let mut malformed = bytes.clone();
            malformed[4..8].copy_from_slice(&end.to_le_bytes());
            assert!(Image::parse(&malformed).is_none());
        }
    }

    #[test]
    fn enforces_single_file_limit() {
        let mut bytes = one_byte_files();
        let last = BIN_APPS.len() - 1;
        assert_ne!(BIN_APPS[last].name, "shell");
        for size in [IMAGE_CAP, IMAGE_CAP + 1] {
            bytes[last * 4..DIRECTORY_LEN].copy_from_slice(&((last + size) as u32).to_le_bytes());
            bytes.resize(DIRECTORY_LEN + last + size, 0);
            assert_eq!(Image::parse(&bytes).is_some(), size == IMAGE_CAP);
        }
        assert!(Image::parse(&vec![0; CAPACITY + 1]).is_none());
    }

    fn build_with_slot_size(target_index: usize, target_size: usize) -> Vec<u8> {
        let mut bytes = vec![0u8; DIRECTORY_LEN];
        let mut end = 0usize;
        for index in 0..BIN_APPS.len() {
            let size = if index == target_index { target_size } else { 1 };
            let fill = (index as u8).wrapping_add(1);
            bytes.resize(DIRECTORY_LEN + end + size, fill);
            end += size;
            bytes[index * 4..index * 4 + 4].copy_from_slice(&(end as u32).to_le_bytes());
        }
        bytes
    }

    #[test]
    fn shell_allows_up_to_shell_image_cap_while_other_bins_stay_capped() {
        let shell_idx = BIN_APPS
            .iter()
            .position(|app| app.name == "shell")
            .expect("shell slot must exist");
        assert_eq!(app_image_cap("shell"), SHELL_IMAGE_CAP);
        assert_eq!(app_image_cap("echo"), IMAGE_CAP);

        for size in [IMAGE_CAP, IMAGE_CAP + 1, SHELL_IMAGE_CAP] {
            let bytes = build_with_slot_size(shell_idx, size);
            let image = Image::parse(&bytes).expect("shell size within 96 KiB should parse");
            let found = image.find("shell").expect("find(shell) must succeed");
            assert_eq!(found.len(), size);
            assert_eq!(found, image.file(shell_idx).unwrap());
            assert_eq!(image.find("does-not-exist"), None);
        }

        let shell_oversize = build_with_slot_size(shell_idx, SHELL_IMAGE_CAP + 1);
        assert!(Image::parse(&shell_oversize).is_none());

        let echo_idx = BIN_APPS
            .iter()
            .position(|app| app.name == "echo")
            .expect("echo slot must exist");
        let echo_at_cap = build_with_slot_size(echo_idx, IMAGE_CAP);
        assert!(Image::parse(&echo_at_cap).is_some());
        let echo_oversize = build_with_slot_size(echo_idx, IMAGE_CAP + 1);
        assert!(Image::parse(&echo_oversize).is_none());
    }
}
