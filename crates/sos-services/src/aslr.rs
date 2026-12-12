//! `aslr` —— `ADR-T7 (D93–D95)` 按进程 4 KiB PIE 虚拟地址空间随机化（ASLR）流派生器。
//!
//! 设计契约：
//! 1. **190 MiB 零冲突 Sv39 PIE 随机装载窗口（`0x4400_0000..0x4FE0_0000`）**：
//!    - 完全避开低位固定 ABI 窗口（`0x4001_F000` 启动页、`0x4002_0000` `stdin`、`0x4003_0000` `stdout`、
//!      `0x402E_F000..0x4030_0000` 硬件 Guard Page 与 64 KiB 弹性栈、`0x4040_0000..0x4120_0000` 数据面/MMIO/目录块、
//!      `0x4200_0000..0x4400_0000` `service-blk` 32 MiB RAMDISK）；
//!    - 完全避开高位服务暂存与堆区窗口（`0x5000_0000..0x6400_0000`）；
//!    - 预留顶部 `512 KiB`（`MAX_MAPPED_PAGES = 128` 页）镜像跨度余量，提供 **48,512 个** 4 KiB 对齐候选基址（~15.57 bits 页级随机熵）。
//! 2. **无硬件真随机源时不阻塞启动并显式标记 `DegradedNoEntropy`**：
//!    - 若平台具备硬件熵源则标记 [`EntropyQuality::HardwareSeeded`]；
//!    - 若平台缺乏 `Zkr` / `virtio-rng` 硬件真随机源（如默认 QEMU `virt`），采用 `(ws_id, boot_ticks, salt)`
//!      初始化 SplitMix64 确定性混合流，绝不阻塞系统引导，同时在遥测与 `dmesg` 中显式标记 [`EntropyQuality::DegradedNoEntropy`]。

use crate::elf::{MAX_MAPPED_PAGES, PAGE_SIZE};

/// 运行时 PIE 随机装载窗口下界（`0x4400_0000`，紧随 `0x4200_0000..0x4400_0000` RAMDISK 窗口之后）。
pub const PIE_ASLR_MIN_VA: usize = 0x4400_0000;
/// 运行时 PIE 随机装载窗口上界（`0x4FE0_0000`，位于 `0x5000_0000` 服务暂存区下方并留出 2 MiB 隔离带）。
pub const PIE_ASLR_MAX_VA: usize = 0x4FE0_0000;
/// 单个 PIE 镜像最大虚拟跨度预留余量（`128 × 4 KiB = 512 KiB`）。
pub const PIE_ASLR_HEADROOM: usize = MAX_MAPPED_PAGES * PAGE_SIZE;
/// 允许选作 PIE 基址的最高 4 KiB 页对齐虚拟地址（含）。
pub const PIE_ASLR_BASE_LIMIT: usize = PIE_ASLR_MAX_VA - PIE_ASLR_HEADROOM;
/// 候选 4 KiB 页槽总数（`(0x4FD8_0000 - 0x4400_0000) / 4096 + 1 = 48,513`）。
pub const PIE_ASLR_SLOT_COUNT: usize = (PIE_ASLR_BASE_LIMIT - PIE_ASLR_MIN_VA) / PAGE_SIZE + 1;

const _: () = {
    assert!(PIE_ASLR_MIN_VA % PAGE_SIZE == 0);
    assert!(PIE_ASLR_MAX_VA % PAGE_SIZE == 0);
    assert!(PIE_ASLR_MIN_VA >= 0x4400_0000);
    assert!(PIE_ASLR_MAX_VA <= 0x5000_0000);
    assert!(PIE_ASLR_BASE_LIMIT > PIE_ASLR_MIN_VA + 0x0100_0000);
};

/// ASLR 随机源质量等级（在线协议编码为 `u8`）。
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntropyQuality {
    /// 未启用随机化（仅用于离线预重定位根引导包 `boot-services.bin`）。
    FixedBoot = 0,
    /// 由硬件真随机源（如 `Zkr` `seed` 或 `virtio-rng`）播种。
    HardwareSeeded = 1,
    /// 缺乏硬件真随机源，采用非阻塞确定性流派生并显式降级标记。
    DegradedNoEntropy = 2,
}

impl EntropyQuality {
    #[inline]
    pub const fn from_code(code: u8) -> Self {
        match code {
            1 => Self::HardwareSeeded,
            2 => Self::DegradedNoEntropy,
            _ => Self::FixedBoot,
        }
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::FixedBoot => "FixedBoot",
            Self::HardwareSeeded => "HardwareSeeded",
            Self::DegradedNoEntropy => "DegradedNoEntropy",
        }
    }
}

/// SplitMix64 无偏 64 位雪崩混合函数（零堆、常数时间）。
#[inline]
pub const fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// 每 Workspace `service-pm` 持有的轻量 PIE 基址派生流状态。
#[derive(Clone, Copy, Debug)]
pub struct AslrStream {
    state: u64,
    seq: u64,
    last_bucket64k: usize,
    quality: EntropyQuality,
}

impl AslrStream {
    pub const UNINIT: Self = Self {
        state: 0x9E37_79B9_7F4A_7C15,
        seq: 0,
        last_bucket64k: 0,
        quality: EntropyQuality::DegradedNoEntropy,
    };

    /// 在无硬件真随机源平台上以 `(ws_id, boot_ticks, salt)` 非阻塞初始化，显式标记 `DegradedNoEntropy`。
    pub const fn init_degraded(ws_id: usize, boot_ticks: u64, salt: u64) -> Self {
        let seed0 = mix64(
            0xD1B5_4A32_D192_ED03u64
                ^ ((ws_id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
                ^ boot_ticks,
        );
        let seed1 = mix64(seed0 ^ salt ^ 0xA24B_AED4_963E_E407);
        Self {
            state: if seed1 == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed1
            },
            seq: 0,
            last_bucket64k: 0,
            quality: EntropyQuality::DegradedNoEntropy,
        }
    }

    /// 使用硬件真随机种子初始化，标记 `HardwareSeeded`。
    pub const fn init_hardware(seed_lo: u64, seed_hi: u64) -> Self {
        let mixed = mix64(seed_lo ^ mix64(seed_hi ^ 0x517C_C1B7_2722_0A95));
        Self {
            state: if mixed == 0 {
                0x517C_C1B7_2722_0A95
            } else {
                mixed
            },
            seq: 0,
            last_bucket64k: 0,
            quality: EntropyQuality::HardwareSeeded,
        }
    }

    #[inline]
    pub const fn quality(&self) -> EntropyQuality {
        self.quality
    }

    #[inline]
    pub const fn generations(&self) -> u64 {
        self.seq
    }

    /// 为下一次 PIE 进程装载派生独立的 4 KiB 对齐虚拟基址（`[PIE_ASLR_MIN_VA, PIE_ASLR_BASE_LIMIT]`），
    /// 并确保相邻两次派生绝不落入同一 64 KiB 区间桶。
    pub fn next_pie_base(&mut self, tag_salt: u64, tick_jitter: u64) -> usize {
        self.seq = self.seq.wrapping_add(1);
        self.state = self
            .state
            .wrapping_add(0x9E37_79B9_7F4A_7C15)
            .wrapping_add(mix64(tag_salt ^ tick_jitter.rotate_left(17)));
        let mut r = mix64(self.state ^ self.seq.wrapping_mul(0xBF58_476D_1CE4_E5B9));
        let mut slot = (r as usize) % PIE_ASLR_SLOT_COUNT;
        let mut base = PIE_ASLR_MIN_VA + slot * PAGE_SIZE;
        if (base & !0xFFFF) == self.last_bucket64k {
            r = mix64(r ^ 0x94D0_49BB_1331_11EB);
            slot = (slot + 37 + ((r as usize) % (PIE_ASLR_SLOT_COUNT - 64))) % PIE_ASLR_SLOT_COUNT;
            base = PIE_ASLR_MIN_VA + slot * PAGE_SIZE;
        }
        self.last_bucket64k = base & !0xFFFF;
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn degraded_stream_marks_quality_and_stays_within_4k_aligned_arena() {
        let mut s = AslrStream::init_degraded(0, 123_456, 0x8520_1000);
        assert_eq!(s.quality(), EntropyQuality::DegradedNoEntropy);
        assert_eq!(s.quality().label(), "DegradedNoEntropy");

        let mut prev_bucket = 0usize;
        let mut unique_pages = [0usize; 64];
        for (i, slot) in unique_pages.iter_mut().enumerate() {
            let base = s.next_pie_base(i as u64 + 1, (i as u64) * 7919);
            assert_eq!(base % PAGE_SIZE, 0, "PIE base must be 4KiB aligned");
            assert!(
                (PIE_ASLR_MIN_VA..=PIE_ASLR_BASE_LIMIT).contains(&base),
                "PIE base {base:#x} out of arena"
            );
            assert!(
                base + PIE_ASLR_HEADROOM <= PIE_ASLR_MAX_VA,
                "max PIE span exceeds arena"
            );
            let bucket = base & !0xFFFF;
            assert_ne!(bucket, prev_bucket, "consecutive spawns shared 64KiB bucket");
            prev_bucket = bucket;
            *slot = base;
        }
        // 验证 64 次连续派生具备充分离散度（至少 60 个互异 4 KiB 基址）。
        unique_pages.sort_unstable();
        let distinct = unique_pages.windows(2).filter(|w| w[0] != w[1]).count() + 1;
        assert!(distinct >= 60, "insufficient ASLR dispersion: {distinct}/64");
    }

    #[test]
    fn hardware_seeded_stream_and_code_roundtrip() {
        let s = AslrStream::init_hardware(0x1122_3344_5566_7788, 0x99AA_BBCC_DDEE_FF00);
        assert_eq!(s.quality(), EntropyQuality::HardwareSeeded);
        assert_eq!(
            EntropyQuality::from_code(EntropyQuality::HardwareSeeded as u8),
            EntropyQuality::HardwareSeeded
        );
        assert_eq!(
            EntropyQuality::from_code(EntropyQuality::DegradedNoEntropy as u8),
            EntropyQuality::DegradedNoEntropy
        );
        assert_eq!(EntropyQuality::from_code(99), EntropyQuality::FixedBoot);
    }
}
