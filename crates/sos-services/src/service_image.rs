//! 常驻/按需系统服务 4 KiB W^X PIE ELF 打包镜像（装入只读共享缓存区 `0x89A0_0000..0x8A00_0000`）。
//!
//! 引导根服务 `service-pm(1)` 与 `service-mm(2)` 由 `boot-services.bin`（`0x8520_1000`）预重定位直装；
//! 其余 6 个受监督常驻服务（`ipc-reg`、`store`、`blk`、`vfs`、`assembler`、`net`）与按需 WASM 执行器
//! `service-exec` 作为标准 `ET_DYN` PIE ELF 打包于本镜像中，由 `service-pm` 在用户态按 4 KiB W^X 页装载与崩溃重拉。

/// 只读共享缓存区中的系统服务 PIE 镜像虚拟/物理基址（`U=1` 只读映射，`6 MiB` 窗口）。
pub const CACHE_VA: usize = 0x89A0_0000;
/// 系统服务打包区总容量上限（`0x89A0_0000..0x8A00_0000` = `6 MiB`）。
pub const CAPACITY: usize = 0x0060_0000;
/// 单个系统服务 PIE ELF 镜像体积上限（`512 KiB`）。
pub const SERVICE_IMAGE_CAP: usize = 512 * 1024;

/// 打包目录固定顺序（与 `pkgimg --system-services` 及 `service-pm` 查找表一致）。
pub const SERVICE_NAMES: &[&str] = &[
    "service-ipc-reg",
    "service-store",
    "service-blk",
    "service-vfs",
    "service-assembler",
    "service-net",
    "service-exec",
];

pub const DIRECTORY_LEN: usize = SERVICE_NAMES.len() * core::mem::size_of::<u32>();

#[derive(Clone, Copy)]
pub struct ServiceImage<'a> {
    directory: &'a [u8],
    payload: &'a [u8],
}

fn end_offset(directory: &[u8], index: usize) -> usize {
    let offset = index * 4;
    u32::from_le_bytes(directory[offset..offset + 4].try_into().unwrap()) as usize
}

impl<'a> ServiceImage<'a> {
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        if bytes.len() > CAPACITY {
            return None;
        }
        let (directory, payload) = bytes.split_at_checked(DIRECTORY_LEN)?;
        let mut start = 0usize;
        for index in 0..SERVICE_NAMES.len() {
            let end = end_offset(directory, index);
            let len = end.checked_sub(start)?;
            if !(1..=SERVICE_IMAGE_CAP).contains(&len) {
                return None;
            }
            start = end;
        }
        (start == payload.len()).then_some(Self { directory, payload })
    }

    pub fn file(&self, index: usize) -> Option<&'a [u8]> {
        if index >= SERVICE_NAMES.len() {
            return None;
        }
        let start = index
            .checked_sub(1)
            .map_or(0, |prev| end_offset(self.directory, prev));
        Some(&self.payload[start..end_offset(self.directory, index)])
    }

    pub fn find(&self, name: &str) -> Option<&'a [u8]> {
        let index = SERVICE_NAMES.iter().position(|&svc| svc == name)?;
        self.file(index)
    }

    pub fn total_bytes(&self) -> usize {
        self.directory.len() + self.payload.len()
    }
}

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
pub fn boot_service_image() -> Option<ServiceImage<'static>> {
    let window = unsafe { core::slice::from_raw_parts(CACHE_VA as *const u8, CAPACITY) };
    let size = DIRECTORY_LEN.checked_add(end_offset(window, SERVICE_NAMES.len() - 1))?;
    ServiceImage::parse(window.get(..size)?)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{vec, vec::Vec};

    fn sample_image(target_idx: usize, target_len: usize) -> Vec<u8> {
        let mut out = vec![0u8; DIRECTORY_LEN];
        let mut end = 0usize;
        for idx in 0..SERVICE_NAMES.len() {
            let len = if idx == target_idx { target_len } else { 8 };
            out.resize(DIRECTORY_LEN + end + len, (idx as u8) + 1);
            end += len;
            out[idx * 4..idx * 4 + 4].copy_from_slice(&(end as u32).to_le_bytes());
        }
        out
    }

    #[test]
    fn parses_and_looks_up_all_seven_system_services() {
        let raw = sample_image(3, 4096);
        let img = ServiceImage::parse(&raw).expect("valid service image");
        assert_eq!(img.total_bytes(), raw.len());
        for (idx, &name) in SERVICE_NAMES.iter().enumerate() {
            let slice = img.find(name).expect("service must exist");
            assert_eq!(slice, img.file(idx).unwrap());
            assert!(slice.iter().all(|&b| b == (idx as u8) + 1));
        }
        assert_eq!(img.find("service-vfs").unwrap().len(), 4096);
        assert_eq!(img.find("service-pm"), None);
        assert_eq!(img.file(SERVICE_NAMES.len()), None);
    }

    #[test]
    fn enforces_per_service_512k_cap_and_exact_payload_bounds() {
        let at_cap = sample_image(0, SERVICE_IMAGE_CAP);
        assert!(ServiceImage::parse(&at_cap).is_some());

        let over_cap = sample_image(0, SERVICE_IMAGE_CAP + 1);
        assert!(ServiceImage::parse(&over_cap).is_none());

        let mut trailing = sample_image(1, 32);
        trailing.push(0);
        assert!(ServiceImage::parse(&trailing).is_none());
    }
}
