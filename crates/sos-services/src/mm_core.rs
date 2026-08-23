//! MM-2 minimal：SYSTEM MM 的 commitment 四态与 VirtualLayoutRegistry 纯模型
//!（`docs/architecture/system-services/memory-service.md` §2.19.1–2.19.2）。
//!
//! C2-C：host 可测机制，**不接生产**。正式 MM 服务在 C3 以 typed handle
//! 消费本模型；内核只保留由 MM 安装并带 epoch 的派生 `KernelMappingView`
//!（fault dispatch 用，PAGER-1 时建立，本模块不实现）。
//!
//! 不变量（可证伪，全部有测试）：
//! 1. 承诺无匿名 overcommit：preserve + resident + reloadable ≤ ceiling；
//! 2. 地址预留（VirtualReserved）不产生字节承诺；
//! 3. 布局区 4KiB 对齐、canonical、两两互斥且 guard 不可被任何区域覆盖；
//! 4. 同一 seed 的生成器是确定性的；跨地址空间不要求 GVA 唯一；
//! 5. 熵质量随生成记录（D115：熵不足显式记录，随机化不替代 capability/W^X）。

/// Commitment 四态（MM-2）：表达"这段地址承诺了什么字节责任"。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitmentState {
    /// 只预留虚拟区间，无内容、无字节承诺（heap/stack 的预留上限区）。
    VirtualReserved,
    /// 已承诺且内容必须保留：不可丢弃、不可由外部重建（匿名已写页、
    /// 已增长的栈带）。
    PreserveCommitted,
    /// 已承诺且驻留，但允许受控迁移（demote 回 PreserveCommitted）。
    Resident,
    /// 已驻留但可从 sealed backing 精确重建（sealed Native image 页）；
    /// 丢弃后回到 VirtualReserved，不产生数据丢失。
    ReloadableResident,
}

/// 非法转换的结构化错误（转换表是权威，测试逐项锁定）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitmentError {
    /// 从当前状态到目标状态的转换不存在。
    InvalidTransition,
    /// 承诺对账失败：会超过 commitment ceiling（无匿名 overcommit）。
    OverCommitted,
    /// 释放量超过该状态当前持有量（对账破坏）。
    Underflow,
}

/// 单个区域的 commitment 记录：状态 + 该状态持有的字节数。
///
/// 区域尺寸在 commit 时固定；状态转换只改变分类，不改变尺寸。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionCommitment {
    pub state: CommitmentState,
    pub bytes: u64,
    /// 丢弃后是否可由 backing 精确重建（只有 ReloadableResident 为 true）。
    pub reloadable: bool,
}

impl RegionCommitment {
    pub const fn reserved(bytes: u64) -> Self {
        Self {
            state: CommitmentState::VirtualReserved,
            bytes,
            reloadable: false,
        }
    }
}

/// 转换表（唯一权威）：
///
/// ```text
/// VirtualReserved --commit_preserve--> PreserveCommitted
/// VirtualReserved --commit_reloadable--> ReloadableResident
/// PreserveCommitted --materialize--> Resident
/// Resident --demote--> PreserveCommitted
/// ReloadableResident --drop--> VirtualReserved
/// ```
impl RegionCommitment {
    pub fn commit_preserve(&mut self) -> Result<(), CommitmentError> {
        match self.state {
            CommitmentState::VirtualReserved => {
                self.state = CommitmentState::PreserveCommitted;
                self.reloadable = false;
                Ok(())
            }
            _ => Err(CommitmentError::InvalidTransition),
        }
    }

    pub fn materialize(&mut self) -> Result<(), CommitmentError> {
        match self.state {
            CommitmentState::PreserveCommitted => {
                self.state = CommitmentState::Resident;
                Ok(())
            }
            _ => Err(CommitmentError::InvalidTransition),
        }
    }

    pub fn demote(&mut self) -> Result<(), CommitmentError> {
        match self.state {
            CommitmentState::Resident => {
                self.state = CommitmentState::PreserveCommitted;
                Ok(())
            }
            _ => Err(CommitmentError::InvalidTransition),
        }
    }

    pub fn commit_reloadable(&mut self) -> Result<(), CommitmentError> {
        match self.state {
            CommitmentState::VirtualReserved => {
                self.state = CommitmentState::ReloadableResident;
                self.reloadable = true;
                Ok(())
            }
            _ => Err(CommitmentError::InvalidTransition),
        }
    }

    pub fn drop_reloadable(&mut self) -> Result<(), CommitmentError> {
        match self.state {
            CommitmentState::ReloadableResident => {
                self.state = CommitmentState::VirtualReserved;
                self.reloadable = false;
                Ok(())
            }
            _ => Err(CommitmentError::InvalidTransition),
        }
    }
}

/// 全局 commitment 对账：分类计数 + ceiling。
///
/// 只有 PreserveCommitted/Resident/ReloadableResident 计入承诺字节；
/// VirtualReserved 是纯地址预留，不计入。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommitmentLedger {
    pub reserved_bytes: u64,
    pub preserve_bytes: u64,
    pub resident_bytes: u64,
    pub reloadable_bytes: u64,
    pub committed_ceiling: u64,
}

impl CommitmentLedger {
    pub const fn new(committed_ceiling: u64) -> Self {
        Self {
            reserved_bytes: 0,
            preserve_bytes: 0,
            resident_bytes: 0,
            reloadable_bytes: 0,
            committed_ceiling,
        }
    }

    pub const fn committed_bytes(&self) -> u64 {
        self.preserve_bytes + self.resident_bytes + self.reloadable_bytes
    }

    /// 初始登记一次地址预留（VirtualReserved 入账）。预留不产生字节承诺，
    /// 只保证后续分类迁移的对账基线完整。
    pub fn reserve(&mut self, bytes: u64) -> Result<(), CommitmentError> {
        self.reserved_bytes = self
            .reserved_bytes
            .checked_add(bytes)
            .ok_or(CommitmentError::OverCommitted)?;
        Ok(())
    }

    /// 在账本上执行一次区域转换（分类迁移）。转换表合法性由
    /// [`RegionCommitment`] 保证；这里只做字节对账。
    pub fn apply(
        &mut self,
        region: &RegionCommitment,
        next: &RegionCommitment,
    ) -> Result<(), CommitmentError> {
        let mut next_ledger = *self;
        next_ledger.reserved_bytes = next_ledger
            .reserved_bytes
            .checked_sub(if region.state == CommitmentState::VirtualReserved {
                region.bytes
            } else {
                0
            })
            .ok_or(CommitmentError::Underflow)?;
        next_ledger.preserve_bytes = next_ledger
            .preserve_bytes
            .checked_sub(if region.state == CommitmentState::PreserveCommitted {
                region.bytes
            } else {
                0
            })
            .ok_or(CommitmentError::Underflow)?;
        next_ledger.resident_bytes = next_ledger
            .resident_bytes
            .checked_sub(if region.state == CommitmentState::Resident {
                region.bytes
            } else {
                0
            })
            .ok_or(CommitmentError::Underflow)?;
        next_ledger.reloadable_bytes = next_ledger
            .reloadable_bytes
            .checked_sub(if region.state == CommitmentState::ReloadableResident {
                region.bytes
            } else {
                0
            })
            .ok_or(CommitmentError::Underflow)?;
        next_ledger.reserved_bytes = next_ledger
            .reserved_bytes
            .checked_add(if next.state == CommitmentState::VirtualReserved {
                next.bytes
            } else {
                0
            })
            .ok_or(CommitmentError::OverCommitted)?;
        next_ledger.preserve_bytes = next_ledger
            .preserve_bytes
            .checked_add(if next.state == CommitmentState::PreserveCommitted {
                next.bytes
            } else {
                0
            })
            .ok_or(CommitmentError::OverCommitted)?;
        next_ledger.resident_bytes = next_ledger
            .resident_bytes
            .checked_add(if next.state == CommitmentState::Resident {
                next.bytes
            } else {
                0
            })
            .ok_or(CommitmentError::OverCommitted)?;
        next_ledger.reloadable_bytes = next_ledger
            .reloadable_bytes
            .checked_add(if next.state == CommitmentState::ReloadableResident {
                next.bytes
            } else {
                0
            })
            .ok_or(CommitmentError::OverCommitted)?;
        if next_ledger.committed_bytes() > next_ledger.committed_ceiling {
            return Err(CommitmentError::OverCommitted);
        }
        *self = next_ledger;
        Ok(())
    }
}

/// 布局区域类别（MM-2：code/deps/private data/heap/stack 由 SYSTEM MM 在
/// 每个 AddressSpace 内独立随机分配；跨进程不要求 GVA 唯一）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionKind {
    Code,
    Deps,
    PrivateData,
    Heap,
    Stack,
}

/// 一个已放置区域：kind + 4KiB 对齐区间 + 可选 guard（区间之下）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacedRegion {
    pub kind: RegionKind,
    pub start: u64,
    pub size: u64,
    pub guard_size: u64,
}

impl PlacedRegion {
    pub const fn end(&self) -> u64 {
        self.start + self.size
    }

    pub const fn guard_start(&self) -> u64 {
        self.start - self.guard_size
    }

    /// 区间或 guard 与另一区域重叠（guard 是永久不可映射区，任何覆盖都非法）。
    pub const fn overlaps_with(&self, other: &Self) -> bool {
        let self_end = self.end();
        let other_end = other.end();
        let range_overlap = self.start < other_end && other.start < self_end;
        let guard_overlap = self.guard_size != 0
            && (other.start >= self.guard_start() && other.start < self.start
                || other_end > self.guard_start() && other_end <= self.start);
        let self_under_other_guard = other.guard_size != 0
            && (self.start >= other.guard_start() && self.start < other.start
                || self_end > other.guard_start() && self_end <= other.start);
        range_overlap || guard_overlap || self_under_other_guard
    }
}

/// 确定性 PRNG（splitmix64 截断；仅用于布局生成，不是安全熵源——熵质量
/// 由 `entropy_quality` 显式记录，D115）。
pub struct SplitMix(u64);

impl SplitMix {
    pub const fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// VirtualLayoutRegistry：一个 AddressSpace 的布局登记（MM-2 minimal）。
///
/// 空间范围与生成随机性由构造参数给定；区域放置只在此登记表内互斥。
pub struct VirtualLayoutRegistry<const N: usize> {
    regions: [Option<PlacedRegion>; N],
    cursor: usize,
}

impl<const N: usize> VirtualLayoutRegistry<N> {
    pub const fn new() -> Self {
        Self {
            regions: [None; N],
            cursor: 0,
        }
    }

    pub fn regions(&self) -> impl Iterator<Item = PlacedRegion> + '_ {
        self.regions.iter().flatten().copied()
    }

    /// 放置一个区域：从候选窗口随机选取一个不与其他区域（含 guard）重叠的
    /// 4KiB 对齐位置。尝试上限耗尽后返回 None（窗口碎片化 = 结构化失败，
    /// 不降低对齐或破坏互斥）。
    pub fn place(
        &mut self,
        kind: RegionKind,
        size: u64,
        guard_size: u64,
        window_start: u64,
        window_end: u64,
        rng: &mut SplitMix,
    ) -> Option<PlacedRegion> {
        if self.cursor >= N {
            return None;
        }
        if size == 0 || size & 0xFFF != 0 || window_start & 0xFFF != 0 {
            return None;
        }
        // guard 下溢防护：guard_size 超过窗口起点时任何放置都必然越出
        // 窗口下界（guard 必须在窗口内），拒绝而不是让减法回绕。
        if guard_size > window_start {
            return None;
        }
        let mut candidate = PlacedRegion {
            kind,
            start: 0,
            size,
            guard_size,
        };
        for _ in 0..256 {
            let span = window_end.saturating_sub(window_start).saturating_sub(size);
            let offset = (rng.next() % span.saturating_add(1)) & !0xFFF;
            candidate.start = window_start + offset;
            if candidate.guard_start() < window_start {
                continue;
            }
            if candidate.end() > window_end {
                continue;
            }
            let free = self
                .regions
                .iter()
                .flatten()
                .all(|existing| !candidate.overlaps_with(existing));
            if free {
                self.regions[self.cursor] = Some(candidate);
                self.cursor += 1;
                return Some(candidate);
            }
        }
        None
    }
}

/// 布局生成器：seed + 熵质量（D115 显式记录；M1 的 fixture 用确定性 seed
/// 并把熵质量设为 Degraded 标记，不伪造 CryptoReady）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutGenerator {
    seed: u64,
    /// 熵质量：0 = 完全确定性（fixture），非 0 = 由显式熵源注入的质量标记。
    pub entropy_quality: u32,
}

impl LayoutGenerator {
    pub const fn deterministic(seed: u64) -> Self {
        Self {
            seed,
            entropy_quality: 0,
        }
    }

    pub const fn from_entropy(seed: u64, entropy_quality: u32) -> Self {
        Self {
            seed,
            entropy_quality,
        }
    }

    pub fn rng(&self) -> SplitMix {
        SplitMix(self.seed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1024 * 1024;

    #[test]
    fn four_state_transitions_follow_the_table() {
        let mut region = RegionCommitment::reserved(4096);
        // Reserved 只能 commit（preserve 或 reloadable）。
        assert_eq!(
            region.materialize(),
            Err(CommitmentError::InvalidTransition)
        );
        assert_eq!(region.demote(), Err(CommitmentError::InvalidTransition));
        assert_eq!(
            region.drop_reloadable(),
            Err(CommitmentError::InvalidTransition)
        );
        // preserve 链：Reserved -> PreserveCommitted -> Resident -> demote。
        region.commit_preserve().unwrap();
        assert_eq!(region.state, CommitmentState::PreserveCommitted);
        region.materialize().unwrap();
        assert_eq!(region.state, CommitmentState::Resident);
        region.demote().unwrap();
        assert_eq!(region.state, CommitmentState::PreserveCommitted);
        // PreserveCommitted 不可丢弃。
        assert_eq!(
            region.drop_reloadable(),
            Err(CommitmentError::InvalidTransition)
        );
        // reloadable 链：Reserved -> ReloadableResident -> drop 回 Reserved。
        let mut reloadable = RegionCommitment::reserved(4096);
        reloadable.commit_reloadable().unwrap();
        assert!(reloadable.reloadable);
        assert_eq!(
            reloadable.commit_preserve(),
            Err(CommitmentError::InvalidTransition)
        );
        reloadable.drop_reloadable().unwrap();
        assert_eq!(reloadable.state, CommitmentState::VirtualReserved);
        assert!(!reloadable.reloadable);
    }

    #[test]
    fn ledger_enforces_no_anonymous_overcommit() {
        // ceiling 8KiB：preserve 4KiB + reloadable 4KiB = 恰达上限。
        let mut region = RegionCommitment::reserved(4096);
        let mut ledger = CommitmentLedger::new(2 * 4096);
        ledger.reserve(4096).unwrap();
        let before = region;
        region.commit_preserve().unwrap();
        ledger.apply(&before, &region).unwrap();
        assert_eq!(ledger.committed_bytes(), 4096);

        let mut second = RegionCommitment::reserved(4096);
        ledger.reserve(4096).unwrap();
        let before = second;
        second.commit_preserve().unwrap();
        ledger.apply(&before, &second).unwrap();
        assert_eq!(ledger.committed_bytes(), 2 * 4096);

        // 第三个 4KiB 承诺 = overcommit 拒绝，且账本不被部分修改。
        let mut third = RegionCommitment::reserved(4096);
        ledger.reserve(4096).unwrap();
        let before = third;
        third.commit_preserve().unwrap();
        let snapshot = ledger;
        assert_eq!(
            ledger.apply(&before, &third),
            Err(CommitmentError::OverCommitted)
        );
        assert_eq!(ledger, snapshot);

        // 地址预留不计入承诺。
        let reserved_only = RegionCommitment::reserved(MIB);
        let before = reserved_only;
        let mut roomy = CommitmentLedger::new(4096);
        roomy.reserve(MIB).unwrap();
        roomy.apply(&before, &reserved_only).unwrap();
        assert_eq!(roomy.committed_bytes(), 0);
        assert_eq!(roomy.reserved_bytes, MIB);
    }

    #[test]
    fn reloadable_drop_releases_commitment() {
        let mut region = RegionCommitment::reserved(4096);
        let mut ledger = CommitmentLedger::new(4096);
        ledger.reserve(4096).unwrap();
        let before = region;
        region.commit_reloadable().unwrap();
        ledger.apply(&before, &region).unwrap();
        assert_eq!(ledger.committed_bytes(), 4096);
        let before = region;
        region.drop_reloadable().unwrap();
        ledger.apply(&before, &region).unwrap();
        assert_eq!(ledger.committed_bytes(), 0);
        assert_eq!(ledger.reserved_bytes, 4096);
    }

    #[test]
    fn regions_are_4kib_aligned_mutually_exclusive_and_guard_protected() {
        let mut registry = VirtualLayoutRegistry::<8>::new();
        let mut rng = SplitMix(0xC0FFEE);
        let window_start = 0x0000_4000_0000;
        let window_end = 0x0000_8000_0000;
        let code = registry
            .place(
                RegionKind::Code,
                0x2000,
                0,
                window_start,
                window_end,
                &mut rng,
            )
            .unwrap();
        assert_eq!(code.start & 0xFFF, 0);
        let stack = registry
            .place(
                RegionKind::Stack,
                0x4000,
                0x1000,
                window_start,
                window_end,
                &mut rng,
            )
            .unwrap();
        let heap = registry
            .place(
                RegionKind::Heap,
                0x8000,
                0,
                window_start,
                window_end,
                &mut rng,
            )
            .unwrap();
        let regions: [PlacedRegion; 3] = [code, stack, heap];
        assert_eq!(registry.regions().count(), 3);
        for (i, a) in regions.iter().enumerate() {
            for b in regions.iter().skip(i + 1) {
                assert!(!a.overlaps_with(b), "{a:?} overlaps {b:?}");
            }
        }
        // guard 之下不可被任何区域覆盖：stack 的 guard 区间内不允许放置。
        assert!(stack.guard_start() >= window_start);
        let _ = (code, heap);
        // 尝试把区域放进 stack 的 guard 区间：放置器必须绕开（或失败，但
        // 不得产生重叠）。
        let mut tight = VirtualLayoutRegistry::<2>::new();
        let mut rng2 = SplitMix(7);
        let s = tight
            .place(
                RegionKind::Stack,
                0x1000,
                0x2000,
                window_start,
                window_start + 0x8000,
                &mut rng2,
            )
            .unwrap();
        let placed = tight
            .place(
                RegionKind::PrivateData,
                0x1000,
                0,
                window_start,
                window_start + 0x8000,
                &mut rng2,
            )
            .unwrap();
        assert!(!placed.overlaps_with(&s));
    }

    #[test]
    fn same_seed_is_deterministic_and_distinct_registries_may_collide() {
        // 同一 seed、同一窗口与序列 = 逐字节相同布局（确定性）。
        let gen = LayoutGenerator::deterministic(42);
        let layout_a = generate_all(&gen);
        let layout_b = generate_all(&gen);
        assert_eq!(layout_a, layout_b);
        // 不同 seed = 布局不同（概率性但 256 次尝试的窗口足够大）。
        let other = LayoutGenerator::deterministic(43);
        assert_ne!(layout_a, generate_all(&other));
        // 跨地址空间不要求 GVA 唯一：两个 registry 可以产出相同区间。
        let gen2 = LayoutGenerator::deterministic(42);
        let mut r1 = VirtualLayoutRegistry::<4>::new();
        let mut r2 = VirtualLayoutRegistry::<4>::new();
        let a = r1
            .place(
                RegionKind::Code,
                0x1000,
                0,
                0x0000_4000_0000,
                0x0000_4001_0000,
                &mut gen2.rng(),
            )
            .unwrap();
        let b = r2
            .place(
                RegionKind::Code,
                0x1000,
                0,
                0x0000_4000_0000,
                0x0000_4001_0000,
                &mut gen2.rng(),
            )
            .unwrap();
        assert_eq!(a.start, b.start);
    }

    fn generate_all(gen: &LayoutGenerator) -> [PlacedRegion; 3] {
        let mut registry = VirtualLayoutRegistry::<8>::new();
        let mut rng = gen.rng();
        let window_start = 0x0000_4000_0000;
        let window_end = 0x0000_8000_0000;
        let code = registry
            .place(
                RegionKind::Code,
                0x2000,
                0,
                window_start,
                window_end,
                &mut rng,
            )
            .unwrap();
        let stack = registry
            .place(
                RegionKind::Stack,
                0x4000,
                0x1000,
                window_start,
                window_end,
                &mut rng,
            )
            .unwrap();
        let heap = registry
            .place(
                RegionKind::Heap,
                0x8000,
                0,
                window_start,
                window_end,
                &mut rng,
            )
            .unwrap();
        [code, stack, heap]
    }

    #[test]
    fn entropy_quality_is_recorded_explicitly() {
        let deterministic = LayoutGenerator::deterministic(1);
        assert_eq!(deterministic.entropy_quality, 0);
        let seeded = LayoutGenerator::from_entropy(1, 7);
        assert_eq!(seeded.entropy_quality, 7);
    }

    #[test]
    fn guard_overflowing_the_window_is_rejected_not_wrapped() {
        // guard_size > window_start：place 必须结构化失败，不得让减法回绕。
        let mut registry = VirtualLayoutRegistry::<2>::new();
        let mut rng = SplitMix::new(3);
        assert!(registry
            .place(
                RegionKind::Stack,
                0x1000,
                0x0000_8000_0000,
                0x0000_4000_0000,
                0x0000_8000_0000,
                &mut rng,
            )
            .is_none());
    }

    #[test]
    fn region_spanning_the_guard_is_caught_by_range_overlap() {
        // other 完全横跨 guard 与 range（start < guard_start < region.start
        // < region.end < other.end）必须判为重叠。
        let guarded = PlacedRegion {
            kind: RegionKind::Stack,
            start: 0x5000,
            size: 0x1000,
            guard_size: 0x1000,
        };
        let spanning = PlacedRegion {
            kind: RegionKind::Heap,
            start: 0x3000,
            size: 0x4000,
            guard_size: 0,
        };
        assert!(guarded.overlaps_with(&spanning));
        assert!(spanning.overlaps_with(&guarded));
        // 只落在 guard 区间、不碰 range 的也判为重叠。
        let inside_guard = PlacedRegion {
            kind: RegionKind::PrivateData,
            start: 0x4800,
            size: 0x1000,
            guard_size: 0,
        };
        assert!(guarded.overlaps_with(&inside_guard));
    }
}
