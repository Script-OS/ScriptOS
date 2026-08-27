//! ScriptOS 唯一的内核 wait core 机制。
//!
//! 本模块不解释 Endpoint/Invocation/Process 等业务对象，也不保存用户 VA。各 typed
//! object 的 arena 把自身 readiness facet 映射为 generational [`WaitSourceId`]；
//! Thread 在同一个 wait/lifecycle gate 内完成 prepare → register → recheck → Waiting。
//! 当前实现是可独立 host test 的单 gate 状态机；SMP 阶段必须给这同一状态机加锁/
//! 原子化，不能另写一个快路径。

use crate::capability::{HandleTable, ObjectAccess, ObjectRef, BUFFER_READ};
use security::{Deadline, GrantUseError, Rights};
use shared::kernel_abi::{
    HandleType, KernelStatus, RawHandle, WaitArguments, WaitControlRequest, WaitOperation,
    WaitSpec as WireWaitSpec, MAX_WAIT_SPECS,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThreadKey {
    pub slot: u32,
    pub generation: u32,
}

impl ThreadKey {
    const INVALID: Self = Self {
        slot: u32::MAX,
        generation: 0,
    };

    pub const fn new(slot: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            None
        } else {
            Some(Self { slot, generation })
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaitSourceId {
    pub slot: u32,
    pub generation: u32,
}

impl WaitSourceId {
    const INVALID: Self = Self {
        slot: u32::MAX,
        generation: 0,
    };
}

/// typed object arena 把对象自身的 wait right、interest mask 和 readiness facet
/// 收束为同一个内部 source。rights 的位义属于 exact object interface，不能由
/// 通用 wait core 猜测。
///
/// 实现必须拒绝缺失该 interface Wait right 的 grant 和未定义 interest bits；调用方
/// 已经校验 object generation、grant deadline 与 revocation。返回的 source 必须在
/// object revoke/death 前先走 [`WaitCore::destroy_source`]，之后才能复用 generation。
/// 本方法只能查询既有 facet，不得创建 source 或发布任何业务 effect。
pub trait WaitObjectAccess: ObjectAccess {
    fn resolve_wait_source(
        &self,
        object: ObjectRef,
        granted_rights: Rights,
        interests: u32,
    ) -> Result<WaitSourceId, KernelStatus>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaitId {
    pub thread: ThreadKey,
    pub generation: u32,
}

impl WaitId {
    const INVALID: Self = Self {
        thread: ThreadKey::INVALID,
        generation: 0,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaitSpec {
    pub source: WaitSourceId,
    pub interests: u32,
    pub observed_sequence: u64,
    pub user_key: u64,
}

impl WaitSpec {
    const EMPTY: Self = Self {
        source: WaitSourceId::INVALID,
        interests: 0,
        observed_sequence: 0,
        user_key: 0,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaitResult {
    pub status: KernelStatus,
    pub user_key: u64,
    pub readiness_sequence: u64,
    pub spec_index: u32,
    /// Exact source level observed at the same sequence snapshot. It is a raceable observation,
    /// not authorization; the consumer must still execute its typed operation/recheck.
    pub readiness: u32,
}

impl WaitResult {
    const fn error(status: KernelStatus) -> Self {
        Self {
            status,
            user_key: 0,
            readiness_sequence: 0,
            spec_index: 0,
            readiness: 0,
        }
    }

    const fn ready(spec: WaitSpec, sequence: u64, readiness: u32, index: usize) -> Self {
        Self {
            status: KernelStatus::Success,
            user_key: spec.user_key,
            readiness_sequence: sequence,
            spec_index: index as u32,
            readiness,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitStart {
    Immediate(WaitResult),
    Prepared(WaitId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitCommit {
    Immediate(WaitResult),
    Waiting,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CancelCause {
    Cancelled,
    Revoked,
    ProcessFrozen,
}

impl CancelCause {
    const fn status(self) -> KernelStatus {
        match self {
            Self::Cancelled => KernelStatus::Cancelled,
            Self::Revoked => KernelStatus::OperationDenied,
            Self::ProcessFrozen => KernelStatus::ProcessExiting,
        }
    }
}

#[derive(Clone, Copy)]
enum SourceSlot {
    Vacant {
        next_generation: u32,
    },
    Live {
        generation: u32,
        readiness: u32,
        sequence: u64,
    },
    Retired,
}

impl SourceSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WaitState {
    Idle,
    Registering,
    Waiting,
    Terminal,
}

#[derive(Clone, Copy)]
struct WaitEntry {
    owner: ThreadKey,
    next_generation: u32,
    active: WaitId,
    state: WaitState,
    specs: [WaitSpec; MAX_WAIT_SPECS as usize],
    spec_count: u8,
    deadline: Deadline,
    result: WaitResult,
}

impl WaitEntry {
    const fn fresh() -> Self {
        Self {
            owner: ThreadKey::INVALID,
            next_generation: 1,
            active: WaitId::INVALID,
            state: WaitState::Idle,
            specs: [WaitSpec::EMPTY; MAX_WAIT_SPECS as usize],
            spec_count: 0,
            deadline: Deadline::new(0, 0),
            result: WaitResult::error(KernelStatus::Cancelled),
        }
    }
}

#[derive(Clone, Copy)]
struct Registration {
    active: bool,
    wait: WaitId,
    source: WaitSourceId,
    spec_index: u8,
}

impl Registration {
    const fn vacant() -> Self {
        Self {
            active: false,
            wait: WaitId::INVALID,
            source: WaitSourceId::INVALID,
            spec_index: 0,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct WakeBatch<const THREADS: usize> {
    waits: [WaitId; THREADS],
    count: usize,
}

impl<const THREADS: usize> WakeBatch<THREADS> {
    pub(crate) const fn new() -> Self {
        Self {
            waits: [WaitId::INVALID; THREADS],
            count: 0,
        }
    }

    pub fn as_slice(&self) -> &[WaitId] {
        &self.waits[..self.count]
    }

    fn push(&mut self, wait: WaitId) {
        debug_assert!(self.count < THREADS);
        self.waits[self.count] = wait;
        self.count += 1;
    }

    /// 在同一个 wait/lifecycle gate 内合并多个发布动作产生的唤醒集合。
    ///
    /// 同一 WaitId 只能进入 scheduler ready queue 一次；typed object 批量终结
    /// （例如 provider death 或 deadline sweep）因此不能把多个局部 batch 直接
    /// 拼接。容量上限仍由“一 Thread 最多一个活跃 wait”保证。
    pub(crate) fn extend(&mut self, other: Self) {
        for wait in other.as_slice() {
            if !self.as_slice().contains(wait) {
                self.push(*wait);
            }
        }
    }
}

/// 固定容量的 wait authority。一个 Thread slot 恰有一个 WaitEntry，所以无法同时
/// 挂入两次 wait；registration pool 耗尽在任何 source mutation 前失败。
pub struct WaitCore<const THREADS: usize, const SOURCES: usize, const REGISTRATIONS: usize> {
    waits: [WaitEntry; THREADS],
    sources: [SourceSlot; SOURCES],
    registrations: [Registration; REGISTRATIONS],
}

impl<const THREADS: usize, const SOURCES: usize, const REGISTRATIONS: usize>
    WaitCore<THREADS, SOURCES, REGISTRATIONS>
{
    pub const fn new() -> Self {
        Self {
            waits: [WaitEntry::fresh(); THREADS],
            sources: [SourceSlot::fresh(); SOURCES],
            registrations: [Registration::vacant(); REGISTRATIONS],
        }
    }

    /// Thread table 发布 exact slot/generation 时绑定其唯一 wait entry。一个旧
    /// generation 没有先解绑就复用 slot 属于 lifecycle bug，不能静默覆盖。
    pub fn bind_thread(&mut self, thread: ThreadKey) -> Result<(), KernelStatus> {
        self.preflight_bind_thread(thread)?;
        // SAFETY：同一个 `&mut self` 覆盖 preflight/commit，期间无 mutation。
        unsafe { self.commit_bind_thread(thread) };
        Ok(())
    }

    /// StartCommit 的 fallible 阶段：确认 exact Thread 槽可以绑定且不覆盖旧
    /// generation。通过后在同一 lifecycle gate 内调用 `commit_bind_thread`。
    pub fn preflight_bind_thread(&self, thread: ThreadKey) -> Result<(), KernelStatus> {
        let slot = thread.slot as usize;
        if thread.generation == 0 || slot >= THREADS {
            return Err(KernelStatus::InvalidHandle);
        }
        let entry = &self.waits[slot];
        if entry.owner != ThreadKey::INVALID {
            return if entry.owner == thread {
                Err(KernelStatus::AlreadyCompleted)
            } else {
                Err(KernelStatus::OperationDenied)
            };
        }
        Ok(())
    }

    /// StartCommit 的不可失败发布阶段。调用前必须在同一 gate 通过
    /// `preflight_bind_thread`，期间不得插入其它 wait/lifecycle mutation。
    /// # Safety
    /// 调用方必须在同一排他 wait/lifecycle gate 内刚通过
    /// [`Self::preflight_bind_thread`]，期间不得发生 WaitCore mutation。
    pub unsafe fn commit_bind_thread(&mut self, thread: ThreadKey) {
        debug_assert!(self.preflight_bind_thread(thread).is_ok());
        let slot = thread.slot as usize;
        let entry = &mut self.waits[slot];
        *entry = WaitEntry::fresh();
        entry.owner = thread;
    }

    /// Thread finalization 解除 exact generation。Registering/Waiting 必须先由
    /// cancel/freeze 赢得 terminal 并 detach；Terminal result 可以在进程死亡时
    /// 由内核丢弃，不要求已经返回用户态。
    pub(crate) fn preflight_unbind_thread(&self, thread: ThreadKey) -> Result<(), KernelStatus> {
        let slot = self.locate_bound_thread(thread)?;
        match self.waits[slot].state {
            WaitState::Registering | WaitState::Waiting => {
                return Err(KernelStatus::OperationDenied)
            }
            WaitState::Idle | WaitState::Terminal => {}
        }
        Ok(())
    }

    /// D90 commit half；调用前在同一 lifecycle gate 通过 preflight，期间不得
    /// 插入 wait mutation。
    pub(crate) unsafe fn commit_unbind_thread(&mut self, thread: ThreadKey) {
        debug_assert!(self.preflight_unbind_thread(thread).is_ok());
        let slot = thread.slot as usize;
        self.detach(self.waits[slot].active);
        self.waits[slot] = WaitEntry::fresh();
    }

    pub fn unbind_thread(&mut self, thread: ThreadKey) -> Result<(), KernelStatus> {
        self.preflight_unbind_thread(thread)?;
        // SAFETY：同一个 `&mut self` 覆盖 preflight/commit，期间无 mutation。
        unsafe { self.commit_unbind_thread(thread) };
        Ok(())
    }

    pub fn create_source(&mut self) -> Result<WaitSourceId, KernelStatus> {
        let slot = self
            .sources
            .iter()
            .position(|source| matches!(source, SourceSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let generation = match self.sources[slot] {
            SourceSlot::Vacant { next_generation } => next_generation,
            SourceSlot::Live { .. } | SourceSlot::Retired => unreachable!(),
        };
        self.sources[slot] = SourceSlot::Live {
            generation,
            readiness: 0,
            sequence: 0,
        };
        Ok(WaitSourceId {
            slot: slot as u32,
            generation,
        })
    }

    /// 第一次 poll、WaitId/registration 预留和挂载。返回 Prepared 后，调用者仍是
    /// Running；只有 [`Self::commit_wait`] 的二次 poll 成功后才可把 Thread 改为
    /// Waiting。
    pub fn prepare_wait(
        &mut self,
        thread: ThreadKey,
        specs: &[WaitSpec],
        deadline: Deadline,
        now: Deadline,
    ) -> Result<WaitStart, KernelStatus> {
        let thread_slot = self.locate_bound_thread(thread)?;
        if deadline.clock_epoch != now.clock_epoch {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        if now.ticks >= deadline.ticks {
            return Ok(WaitStart::Immediate(WaitResult::error(
                KernelStatus::DeadlineExceeded,
            )));
        }
        if specs.len() > MAX_WAIT_SPECS as usize {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if self.waits[thread_slot].state != WaitState::Idle {
            return Err(KernelStatus::OperationDenied);
        }

        self.validate_specs(specs)?;
        if let Some(result) = self.poll_specs(specs) {
            return Ok(WaitStart::Immediate(result));
        }

        let mut registration_slots = [usize::MAX; MAX_WAIT_SPECS as usize];
        let mut found = 0;
        for (slot, registration) in self.registrations.iter().enumerate() {
            if !registration.active && found < specs.len() {
                registration_slots[found] = slot;
                found += 1;
            }
        }
        if found != specs.len() {
            return Err(KernelStatus::ResourceExhausted);
        }

        let wait_generation = self.waits[thread_slot].next_generation;
        if wait_generation == 0 {
            return Err(KernelStatus::ResourceExhausted);
        }
        let wait = WaitId {
            thread,
            generation: wait_generation,
        };
        let entry = &mut self.waits[thread_slot];
        entry.next_generation = if wait_generation == u32::MAX {
            0
        } else {
            wait_generation + 1
        };
        entry.active = wait;
        entry.state = WaitState::Registering;
        entry.spec_count = specs.len() as u8;
        entry.deadline = deadline;
        entry.result = WaitResult::error(KernelStatus::Cancelled);
        entry.specs.fill(WaitSpec::EMPTY);
        entry.specs[..specs.len()].copy_from_slice(specs);

        for (index, spec) in specs.iter().enumerate() {
            self.registrations[registration_slots[index]] = Registration {
                active: true,
                wait,
                source: spec.source,
                spec_index: index as u8,
            };
        }
        Ok(WaitStart::Prepared(wait))
    }

    /// registration 后二次 poll 与唯一 Waiting 提交点。调用方必须在同一
    /// wait/lifecycle gate 内确认 Process 尚未 freeze，再根据 Waiting 结果改变
    /// Thread state。
    pub fn commit_wait(&mut self, wait: WaitId, now: Deadline) -> Result<WaitCommit, KernelStatus> {
        let slot = self.locate_wait(wait)?;
        match self.waits[slot].state {
            WaitState::Terminal => return Ok(WaitCommit::Immediate(self.waits[slot].result)),
            WaitState::Registering => {}
            WaitState::Idle | WaitState::Waiting => return Err(KernelStatus::AlreadyCompleted),
        }
        if self.waits[slot].deadline.clock_epoch != now.clock_epoch {
            self.terminal(wait, WaitResult::error(KernelStatus::ClockEpochMismatch))?;
            return Ok(WaitCommit::Immediate(self.waits[slot].result));
        }
        if now.ticks >= self.waits[slot].deadline.ticks {
            self.terminal(wait, WaitResult::error(KernelStatus::DeadlineExceeded))?;
            return Ok(WaitCommit::Immediate(self.waits[slot].result));
        }

        let spec_count = self.waits[slot].spec_count as usize;
        let specs = self.waits[slot].specs;
        if let Some(result) = self.poll_specs(&specs[..spec_count]) {
            self.terminal(wait, result)?;
            return Ok(WaitCommit::Immediate(result));
        }
        self.waits[slot].state = WaitState::Waiting;
        Ok(WaitCommit::Waiting)
    }

    /// 发布 source readiness 和单调 sequence。只有已经 Waiting 的 WaitId 进入返回
    /// batch；Registering wait 只提交 terminal，原 Running Thread 由 commit_wait
    /// 直接观察，不得重复入 ready queue。
    pub fn publish_readiness(
        &mut self,
        source: WaitSourceId,
        readiness: u32,
    ) -> Result<WakeBatch<THREADS>, KernelStatus> {
        let source_slot = self.locate_source(source)?;
        let sequence = match self.sources[source_slot] {
            SourceSlot::Live { sequence, .. } if sequence == u64::MAX => {
                return Err(KernelStatus::ResourceExhausted)
            }
            SourceSlot::Live { sequence, .. } => sequence + 1,
            SourceSlot::Vacant { .. } | SourceSlot::Retired => unreachable!(),
        };
        self.sources[source_slot] = SourceSlot::Live {
            generation: source.generation,
            readiness,
            sequence,
        };

        let registrations = self.registrations;
        let mut wakes = WakeBatch::new();
        for registration in registrations {
            if !registration.active || registration.source != source {
                continue;
            }
            let wait_slot = match self.locate_wait(registration.wait) {
                Ok(slot) => slot,
                Err(_) => continue,
            };
            let spec = self.waits[wait_slot].specs[registration.spec_index as usize];
            if readiness & spec.interests == 0 && sequence == spec.observed_sequence {
                continue;
            }
            let was_waiting = self.waits[wait_slot].state == WaitState::Waiting;
            if self
                .terminal(
                    registration.wait,
                    WaitResult::ready(spec, sequence, readiness, registration.spec_index as usize),
                )
                .is_ok()
                && was_waiting
            {
                wakes.push(registration.wait);
            }
        }
        Ok(wakes)
    }

    /// typed object 在开始跨 arena transaction 前验证下一次 readiness publish 必然
    /// 可提交。联合 gate 内通过该检查后，只要 source 未被另一路修改，随后的
    /// `publish_readiness` 不再因 generation/sequence 失败。
    pub fn preflight_publish_readiness(&self, source: WaitSourceId) -> Result<(), KernelStatus> {
        let source_slot = self.locate_source(source)?;
        match self.sources[source_slot] {
            SourceSlot::Live {
                sequence: u64::MAX, ..
            } => Err(KernelStatus::ResourceExhausted),
            SourceSlot::Live { .. } => Ok(()),
            SourceSlot::Vacant { .. } | SourceSlot::Retired => unreachable!(),
        }
    }

    /// Typed providers use this inside their joint mutation gate to bind an external monotonic
    /// sequence to the one authoritative WaitSource sequence. It is not exposed through Native.
    pub(crate) fn source_snapshot(&self, source: WaitSourceId) -> Result<(u64, u32), KernelStatus> {
        let source_slot = self.locate_source(source)?;
        match self.sources[source_slot] {
            SourceSlot::Live {
                sequence,
                readiness,
                ..
            } => Ok((sequence, readiness)),
            SourceSlot::Vacant { .. } | SourceSlot::Retired => unreachable!(),
        }
    }

    /// Publish a provider-owned level only when its external sequence is exactly the next source
    /// sequence. `u64::MAX` stays reserved for the later terminal publication path.
    pub(crate) fn publish_readiness_exact(
        &mut self,
        source: WaitSourceId,
        sequence: u64,
        readiness: u32,
    ) -> Result<WakeBatch<THREADS>, KernelStatus> {
        let (current, _) = self.source_snapshot(source)?;
        if sequence == u64::MAX || current.checked_add(1) != Some(sequence) {
            return Err(KernelStatus::StalePermit);
        }
        self.publish_readiness(source, readiness)
    }

    /// Consume an exact level without manufacturing another readiness event. This is the ack half
    /// for level-triggered providers: the next hardware event remains sequence `N + 1`.
    pub(crate) fn consume_readiness_exact(
        &mut self,
        source: WaitSourceId,
        sequence: u64,
        readiness: u32,
    ) -> Result<(), KernelStatus> {
        let source_slot = self.locate_source(source)?;
        match self.sources[source_slot] {
            SourceSlot::Live {
                generation,
                readiness: found_readiness,
                sequence: found_sequence,
            } if found_sequence == sequence && found_readiness == readiness => {
                self.sources[source_slot] = SourceSlot::Live {
                    generation,
                    readiness: 0,
                    sequence,
                };
                Ok(())
            }
            SourceSlot::Live { .. } => Err(KernelStatus::StalePermit),
            SourceSlot::Vacant { .. } | SourceSlot::Retired => unreachable!(),
        }
    }

    /// Publish the one irreversible terminal snapshot for a typed source. Terminal does not use
    /// the ordinary `N + 1` sequence: `u64::MAX` is reserved for this transition so no provider
    /// event can be appended after object death. An exact retry observes the same snapshot and
    /// produces no duplicate wake.
    pub(crate) fn publish_terminal_readiness(
        &mut self,
        source: WaitSourceId,
        readiness: u32,
    ) -> Result<WakeBatch<THREADS>, KernelStatus> {
        if readiness == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let source_slot = self.locate_source(source)?;
        match self.sources[source_slot] {
            SourceSlot::Live {
                readiness: found,
                sequence: u64::MAX,
                ..
            } if found == readiness => return Ok(WakeBatch::new()),
            SourceSlot::Live {
                sequence: u64::MAX, ..
            } => return Err(KernelStatus::StalePermit),
            SourceSlot::Live { .. } => {}
            SourceSlot::Vacant { .. } | SourceSlot::Retired => unreachable!(),
        }
        self.sources[source_slot] = SourceSlot::Live {
            generation: source.generation,
            readiness,
            sequence: u64::MAX,
        };

        let registrations = self.registrations;
        let mut wakes = WakeBatch::new();
        for registration in registrations {
            if !registration.active || registration.source != source {
                continue;
            }
            let wait_slot = match self.locate_wait(registration.wait) {
                Ok(slot) => slot,
                Err(_) => continue,
            };
            let spec = self.waits[wait_slot].specs[registration.spec_index as usize];
            let was_waiting = self.waits[wait_slot].state == WaitState::Waiting;
            if self
                .terminal(
                    registration.wait,
                    WaitResult::ready(spec, u64::MAX, readiness, registration.spec_index as usize),
                )
                .is_ok()
                && was_waiting
            {
                wakes.push(registration.wait);
            }
        }
        Ok(wakes)
    }

    pub(crate) fn preflight_publish_terminal_readiness(
        &self,
        source: WaitSourceId,
        readiness: u32,
    ) -> Result<(), KernelStatus> {
        if readiness == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let source_slot = self.locate_source(source)?;
        match self.sources[source_slot] {
            SourceSlot::Live {
                readiness: found,
                sequence: u64::MAX,
                ..
            } if found == readiness => Ok(()),
            SourceSlot::Live {
                sequence: u64::MAX, ..
            } => Err(KernelStatus::StalePermit),
            SourceSlot::Live { .. } => Ok(()),
            SourceSlot::Vacant { .. } | SourceSlot::Retired => unreachable!(),
        }
    }

    /// The lifecycle owner uses this before an external teardown effect. Passing this preflight
    /// proves that Terminal was already published and every registration was detached; the later
    /// source-generation commit is therefore local and infallible under the same mutation gate.
    pub(crate) fn preflight_destroy_terminal_source(
        &self,
        source: WaitSourceId,
        readiness: u32,
    ) -> Result<(), KernelStatus> {
        if self.source_snapshot(source)? != (u64::MAX, readiness)
            || self
                .registrations
                .iter()
                .any(|registration| registration.active && registration.source == source)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// 取消者赢得唯一 terminal transition。返回值表示调用方是否应把此前真正
    /// Waiting 的 Thread 放回 ready queue；ProcessFrozen 会保留 Process freeze
    /// authority，因此即使 Thread 原来在 Waiting 也不会返回给用户态。
    pub fn cancel_wait(&mut self, wait: WaitId, cause: CancelCause) -> Result<bool, KernelStatus> {
        let slot = self.locate_wait(wait)?;
        let was_waiting = self.waits[slot].state == WaitState::Waiting;
        self.terminal(wait, WaitResult::error(cause.status()))?;
        Ok(was_waiting && cause != CancelCause::ProcessFrozen)
    }

    /// D90 通过 exact Thread generation 撤下 wait，而不是要求 PM 或调用者持有
    /// WaitId。已经 Terminal 表示其他原因先赢，但 freeze 仍然可以继续阻止 Thread
    /// 返回用户态；Registering/Waiting 则在这里提交 ProcessFrozen 并 detach。
    pub(crate) fn preflight_freeze_thread(&self, thread: ThreadKey) -> Result<(), KernelStatus> {
        self.locate_bound_thread(thread).map(|_| ())
    }

    pub fn freeze_thread(&mut self, thread: ThreadKey) -> Result<(), KernelStatus> {
        self.preflight_freeze_thread(thread)?;
        let slot = self.locate_bound_thread(thread)?;
        match self.waits[slot].state {
            WaitState::Idle | WaitState::Terminal => Ok(()),
            WaitState::Registering | WaitState::Waiting => {
                let wait = self.waits[slot].active;
                self.terminal(wait, WaitResult::error(CancelCause::ProcessFrozen.status()))
            }
        }
    }

    /// 返回全部 Registering/Waiting 项中的最早绝对 deadline。不同 ClockEpoch 的
    /// tick 不可比较；调用方必须先用当前 epoch 执行 [`Self::expire_due`]，把旧 epoch
    /// wait 终止，再重新查询并编程 timer。
    pub fn next_deadline(&self) -> Result<Option<Deadline>, KernelStatus> {
        let mut earliest: Option<Deadline> = None;
        for entry in &self.waits {
            if entry.state != WaitState::Registering && entry.state != WaitState::Waiting {
                continue;
            }
            earliest = match earliest {
                None => Some(entry.deadline),
                Some(found) if found.clock_epoch != entry.deadline.clock_epoch => {
                    return Err(KernelStatus::ClockEpochMismatch)
                }
                Some(found) if entry.deadline.ticks < found.ticks => Some(entry.deadline),
                Some(found) => Some(found),
            };
        }
        Ok(earliest)
    }

    /// 以当前 BootMonotonic 时刻赢得所有已到期 wait 的唯一 terminal transition。
    /// Registering Thread 仍在内核调用路径上，只保存 terminal result；此前真正
    /// Waiting 的 Thread 才进入 WakeBatch，供 scheduler 各入 Ready 一次。
    pub fn expire_due(&mut self, now: Deadline) -> WakeBatch<THREADS> {
        let mut wakes = WakeBatch::new();
        for slot in 0..THREADS {
            let state = self.waits[slot].state;
            if state != WaitState::Registering && state != WaitState::Waiting {
                continue;
            }
            let deadline = self.waits[slot].deadline;
            if deadline.clock_epoch == now.clock_epoch && now.ticks < deadline.ticks {
                continue;
            }
            let wait = self.waits[slot].active;
            let status = if deadline.clock_epoch == now.clock_epoch {
                KernelStatus::DeadlineExceeded
            } else {
                KernelStatus::ClockEpochMismatch
            };
            let was_waiting = state == WaitState::Waiting;
            self.terminal(wait, WaitResult::error(status))
                .expect("active wait scanned by expire_due must remain valid");
            if was_waiting {
                wakes.push(wait);
            }
        }
        wakes
    }

    /// source 销毁先以 ProviderDead 终止并 detach 全部 waiter，再推进 source
    /// generation。返回 batch 只含此前真正 Waiting 的 Thread。
    pub(crate) fn preflight_destroy_source(
        &self,
        source: WaitSourceId,
    ) -> Result<(), KernelStatus> {
        self.locate_source(source).map(|_| ())
    }

    pub fn destroy_source(
        &mut self,
        source: WaitSourceId,
    ) -> Result<WakeBatch<THREADS>, KernelStatus> {
        let source_slot = self.locate_source(source)?;
        let registrations = self.registrations;
        let mut wakes = WakeBatch::new();
        for registration in registrations {
            if !registration.active || registration.source != source {
                continue;
            }
            let wait_slot = match self.locate_wait(registration.wait) {
                Ok(slot) => slot,
                Err(_) => continue,
            };
            let was_waiting = self.waits[wait_slot].state == WaitState::Waiting;
            if self
                .terminal(
                    registration.wait,
                    WaitResult::error(KernelStatus::ProviderDead),
                )
                .is_ok()
                && was_waiting
            {
                wakes.push(registration.wait);
            }
        }
        self.sources[source_slot] = if source.generation == u32::MAX {
            SourceSlot::Retired
        } else {
            SourceSlot::Vacant {
                next_generation: source.generation + 1,
            }
        };
        Ok(wakes)
    }

    /// Thread 恢复 syscall 时取得 kernel-owned result，并释放 per-Thread WaitId。
    /// wake path 从不接收或写入用户 buffer。
    pub fn take_result(&mut self, wait: WaitId) -> Result<WaitResult, KernelStatus> {
        let slot = self.locate_wait(wait)?;
        if self.waits[slot].state != WaitState::Terminal {
            return Err(KernelStatus::WouldBlock);
        }
        let result = self.waits[slot].result;
        let owner = self.waits[slot].owner;
        let next_generation = self.waits[slot].next_generation;
        self.waits[slot] = WaitEntry::fresh();
        self.waits[slot].owner = owner;
        self.waits[slot].next_generation = next_generation;
        Ok(result)
    }

    pub fn registration_count(&self) -> usize {
        self.registrations
            .iter()
            .filter(|registration| registration.active)
            .count()
    }

    fn validate_specs(&self, specs: &[WaitSpec]) -> Result<(), KernelStatus> {
        for (index, spec) in specs.iter().enumerate() {
            if spec.interests == 0 {
                return Err(KernelStatus::InvalidDescriptor);
            }
            self.locate_source(spec.source)?;
            if specs[..index]
                .iter()
                .any(|previous| previous.source == spec.source)
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
        }
        Ok(())
    }

    fn poll_specs(&self, specs: &[WaitSpec]) -> Option<WaitResult> {
        for (index, spec) in specs.iter().enumerate() {
            let source_slot = spec.source.slot as usize;
            match self.sources.get(source_slot).copied() {
                Some(SourceSlot::Live {
                    generation,
                    readiness,
                    sequence,
                }) if generation == spec.source.generation => {
                    if readiness & spec.interests != 0 || sequence != spec.observed_sequence {
                        return Some(WaitResult::ready(*spec, sequence, readiness, index));
                    }
                }
                _ => return Some(WaitResult::error(KernelStatus::ProviderDead)),
            }
        }
        None
    }

    fn locate_source(&self, source: WaitSourceId) -> Result<usize, KernelStatus> {
        let slot = source.slot as usize;
        if source.generation == 0 || slot >= SOURCES {
            return Err(KernelStatus::InvalidHandle);
        }
        match self.sources[slot] {
            SourceSlot::Live { generation, .. } if generation == source.generation => Ok(slot),
            SourceSlot::Live { .. } | SourceSlot::Vacant { .. } | SourceSlot::Retired => {
                Err(KernelStatus::StaleHandle)
            }
        }
    }

    fn locate_bound_thread(&self, thread: ThreadKey) -> Result<usize, KernelStatus> {
        let slot = thread.slot as usize;
        if thread.generation == 0 || slot >= THREADS {
            return Err(KernelStatus::InvalidHandle);
        }
        if self.waits[slot].owner != thread {
            return Err(KernelStatus::StaleHandle);
        }
        Ok(slot)
    }

    fn locate_wait(&self, wait: WaitId) -> Result<usize, KernelStatus> {
        let slot = wait.thread.slot as usize;
        if wait.thread.generation == 0 || wait.generation == 0 || slot >= THREADS {
            return Err(KernelStatus::InvalidHandle);
        }
        let entry = &self.waits[slot];
        if entry.state == WaitState::Idle || entry.active != wait {
            return Err(KernelStatus::StaleHandle);
        }
        Ok(slot)
    }

    /// 单一 Pending(Registering|Waiting) → Terminal transition。返回错误表示另一
    /// terminal cause 已经获胜；调用方不得再次 enqueue。
    fn terminal(&mut self, wait: WaitId, result: WaitResult) -> Result<(), KernelStatus> {
        let slot = self.locate_wait(wait)?;
        match self.waits[slot].state {
            WaitState::Registering | WaitState::Waiting => {
                self.waits[slot].state = WaitState::Terminal;
                self.waits[slot].result = result;
                self.detach(wait);
                Ok(())
            }
            WaitState::Terminal => Err(KernelStatus::AlreadyCompleted),
            WaitState::Idle => Err(KernelStatus::StaleHandle),
        }
    }

    fn detach(&mut self, wait: WaitId) {
        for registration in &mut self.registrations {
            if registration.active && registration.wait == wait {
                *registration = Registration::vacant();
            }
        }
    }
}

impl<const THREADS: usize, const SOURCES: usize, const REGISTRATIONS: usize> Default
    for WaitCore<THREADS, SOURCES, REGISTRATIONS>
{
    fn default() -> Self {
        Self::new()
    }
}

/// 把已经通过寄存器级解码的 WaitOne/WaitMany request 解析成内部 source，并完成第一次
/// poll/registration prepare。它不会提交 Thread::Waiting；调用者必须在同一个
/// lifecycle gate 内检查 D90 后再调用 [`WaitCore::commit_wait`]。
///
/// 所有 BufferHandle、target handle、grant、revocation、interest 和重复 source 都
/// 在 `WaitCore` 发生 mutation 前完成。AtomicWait/Wake 需要 MM 的 MappingRecord，
/// 不允许在该路径里退化成裸 VA source。
/// 调用方必须共同持有当前 Process handle gate、object arena gate、wait gate 和
/// Thread lifecycle gate；SMP 实现不得在这些验证和 registration publish 之间放锁。
pub fn prepare_wait_control<
    O: WaitObjectAccess,
    const HANDLES: usize,
    const THREADS: usize,
    const SOURCES: usize,
    const REGISTRATIONS: usize,
>(
    table: &HandleTable<HANDLES>,
    objects: &O,
    waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    thread: ThreadKey,
    request: WaitControlRequest,
    now: Deadline,
) -> Result<WaitStart, KernelStatus> {
    enum Input {
        Many {
            spec_count: usize,
            buffer: RawHandle,
        },
        One(WireWaitSpec),
    }

    let input = match request.arguments {
        WaitArguments::Many {
            spec_count,
            spec_buffer,
        } if request.control.operation() == WaitOperation::WaitMany
            && request.control.spec_count() == spec_count =>
        {
            Input::Many {
                spec_count: spec_count as usize,
                buffer: spec_buffer,
            }
        }
        WaitArguments::One {
            target,
            interests,
            expected,
        } if request.control.operation() == WaitOperation::WaitOne
            && request.control.spec_count() == 0 =>
        {
            Input::One(WireWaitSpec {
                target,
                interests,
                flags: 0,
                expected,
                user_key: 0,
            })
        }
        WaitArguments::Many { .. }
        | WaitArguments::One { .. }
        | WaitArguments::AtomicWait { .. }
        | WaitArguments::AtomicWake { .. } => return Err(KernelStatus::InvalidDescriptor),
    };
    if !request.deadline.is_well_formed() {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let deadline = Deadline::new(request.deadline.ticks, request.deadline.clock_epoch);
    if deadline.clock_epoch != now.clock_epoch {
        return Err(KernelStatus::ClockEpochMismatch);
    }
    if now.ticks >= deadline.ticks {
        return Ok(WaitStart::Immediate(WaitResult::error(
            KernelStatus::DeadlineExceeded,
        )));
    }
    let (spec_count, spec_buffer) = match input {
        Input::One(wire) => {
            let spec = resolve_wire_wait_spec(table, objects, wire, deadline)?;
            return waits.prepare_wait(thread, core::slice::from_ref(&spec), deadline, now);
        }
        Input::Many { spec_count, buffer } => (spec_count, buffer),
    };
    if spec_count == 0 {
        if spec_buffer != RawHandle::INVALID {
            return Err(KernelStatus::InvalidDescriptor);
        }
        return waits.prepare_wait(thread, &[], deadline, now);
    }
    if spec_count > MAX_WAIT_SPECS as usize || spec_buffer == RawHandle::INVALID {
        return Err(KernelStatus::InvalidDescriptor);
    }

    let buffer = *table.resolve(spec_buffer, HandleType::Buffer, BUFFER_READ)?;
    let buffer_revocation = objects.current_revocation(buffer.object)?;
    buffer
        .grant
        .permits(BUFFER_READ, now, 0, buffer_revocation)
        .map_err(map_grant_use_error)?;

    let byte_count = spec_count * WireWaitSpec::BYTE_LEN;
    if objects.buffer_len(buffer.object)? < byte_count {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let mut bytes = [0u8; MAX_WAIT_SPECS as usize * WireWaitSpec::BYTE_LEN];
    objects.read_buffer_exact(buffer.object, &mut bytes[..byte_count])?;

    let mut specs = [WaitSpec::EMPTY; MAX_WAIT_SPECS as usize];
    for (index, resolved) in specs.iter_mut().enumerate().take(spec_count) {
        let offset = index * WireWaitSpec::BYTE_LEN;
        let mut record = [0u8; WireWaitSpec::BYTE_LEN];
        record.copy_from_slice(&bytes[offset..offset + WireWaitSpec::BYTE_LEN]);
        let wire = WireWaitSpec::from_le_bytes(record);
        if !wire.is_well_formed() || wire.interests == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }

        *resolved = resolve_wire_wait_spec(table, objects, wire, deadline)?;
    }

    waits.prepare_wait(thread, &specs[..spec_count], deadline, now)
}

fn resolve_wire_wait_spec<O: WaitObjectAccess, const HANDLES: usize>(
    table: &HandleTable<HANDLES>,
    objects: &O,
    wire: WireWaitSpec,
    deadline: Deadline,
) -> Result<WaitSpec, KernelStatus> {
    if !wire.is_well_formed() || wire.interests == 0 {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let parts = wire.target.decode().ok_or(KernelStatus::InvalidHandle)?;
    let capability = *table.resolve(wire.target, parts.kind, Rights::NONE)?;
    let target_revocation = objects.current_revocation(capability.object)?;
    capability
        .grant
        .permits(Rights::NONE, deadline, 0, target_revocation)
        .map_err(map_grant_use_error)?;
    let source = objects.resolve_wait_source(
        capability.object,
        capability.grant.bounds.rights,
        wire.interests,
    )?;
    Ok(WaitSpec {
        source,
        interests: wire.interests,
        observed_sequence: wire.expected,
        user_key: wire.user_key,
    })
}

fn map_grant_use_error(error: GrantUseError) -> KernelStatus {
    match error {
        GrantUseError::ClockEpochMismatch => KernelStatus::ClockEpochMismatch,
        GrantUseError::DeadlineExceeded => KernelStatus::DeadlineExceeded,
        GrantUseError::RightsDenied | GrantUseError::BudgetExceeded | GrantUseError::Revoked => {
            KernelStatus::OperationDenied
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;
    use security::{GrantBounds, GrantCeiling, RevocationStamp};
    use shared::kernel_abi::{AbsoluteDeadline, WaitControlWord};

    type Core = WaitCore<4, 4, 4>;
    const WAIT_RIGHT: Rights = Rights::from_bits(1 << 6);

    struct FormalObjects {
        buffer: ObjectRef,
        target: ObjectRef,
        source: WaitSourceId,
        buffer_revocation: RevocationStamp,
        target_revocation: RevocationStamp,
        bytes: [u8; MAX_WAIT_SPECS as usize * WireWaitSpec::BYTE_LEN],
        byte_count: usize,
        reads: Cell<usize>,
    }

    impl ObjectAccess for FormalObjects {
        fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
            if object == self.buffer {
                Ok(self.buffer_revocation)
            } else if object == self.target {
                Ok(self.target_revocation)
            } else {
                Err(KernelStatus::ProviderDead)
            }
        }

        fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
            if object == self.buffer {
                Ok(self.byte_count)
            } else {
                Err(KernelStatus::WrongHandleType)
            }
        }

        fn read_buffer_exact(
            &self,
            object: ObjectRef,
            output: &mut [u8],
        ) -> Result<(), KernelStatus> {
            self.reads.set(self.reads.get() + 1);
            if object != self.buffer || output.len() > self.byte_count {
                return Err(KernelStatus::InvalidDescriptor);
            }
            output.copy_from_slice(&self.bytes[..output.len()]);
            Ok(())
        }

        fn retain(&mut self, _object: ObjectRef) -> Result<(), KernelStatus> {
            Ok(())
        }

        fn release(&mut self, _object: ObjectRef) {}
    }

    impl WaitObjectAccess for FormalObjects {
        fn resolve_wait_source(
            &self,
            object: ObjectRef,
            granted_rights: Rights,
            interests: u32,
        ) -> Result<WaitSourceId, KernelStatus> {
            if object != self.target {
                return Err(KernelStatus::ProviderDead);
            }
            if !granted_rights.contains(WAIT_RIGHT) {
                return Err(KernelStatus::OperationDenied);
            }
            if interests & !1 != 0 {
                return Err(KernelStatus::InvalidDescriptor);
            }
            Ok(self.source)
        }
    }

    fn object(kind: HandleType, slot: u32) -> ObjectRef {
        ObjectRef::new(kind, slot, 1).unwrap()
    }

    fn grant(rights: Rights, deadline: Deadline, revocation: RevocationStamp) -> GrantCeiling {
        GrantCeiling::new(GrantBounds::new(rights, deadline, 1, 0), revocation)
    }

    fn wait_request(
        spec_buffer: RawHandle,
        spec_count: u8,
        deadline: Deadline,
    ) -> WaitControlRequest {
        WaitControlRequest {
            control: WaitControlWord::new(WaitOperation::WaitMany, spec_count).unwrap(),
            deadline: AbsoluteDeadline::new(deadline.ticks, deadline.clock_epoch),
            arguments: WaitArguments::Many {
                spec_count,
                spec_buffer,
            },
        }
    }

    fn wait_one_request(
        target: RawHandle,
        interests: u32,
        expected: u64,
        deadline: Deadline,
    ) -> WaitControlRequest {
        WaitControlRequest {
            control: WaitControlWord::new(WaitOperation::WaitOne, 0).unwrap(),
            deadline: AbsoluteDeadline::new(deadline.ticks, deadline.clock_epoch),
            arguments: WaitArguments::One {
                target,
                interests,
                expected,
            },
        }
    }

    fn formal_fixture(
        target_rights: Rights,
        target_revocation: RevocationStamp,
        interests: u32,
        flags: u32,
    ) -> (HandleTable<4>, FormalObjects, Core, RawHandle, RawHandle) {
        let mut waits = core();
        let source = waits.create_source().unwrap();
        let buffer_object = object(HandleType::Buffer, 1);
        let target_object = object(HandleType::Invocation, 2);
        let mut table = HandleTable::new();
        let buffer = table
            .issue(
                buffer_object,
                grant(BUFFER_READ, Deadline::new(100, 7), target_revocation),
            )
            .unwrap();
        let target = table
            .issue(
                target_object,
                grant(target_rights, Deadline::new(100, 7), target_revocation),
            )
            .unwrap();

        let wire = WireWaitSpec {
            target,
            interests,
            flags,
            expected: 0,
            user_key: 0x55,
        };
        let mut bytes = [0u8; MAX_WAIT_SPECS as usize * WireWaitSpec::BYTE_LEN];
        bytes[..WireWaitSpec::BYTE_LEN].copy_from_slice(&wire.to_le_bytes());
        (
            table,
            FormalObjects {
                buffer: buffer_object,
                target: target_object,
                source,
                buffer_revocation: target_revocation,
                target_revocation,
                bytes,
                byte_count: WireWaitSpec::BYTE_LEN,
                reads: Cell::new(0),
            },
            waits,
            buffer,
            target,
        )
    }

    fn thread(slot: u32, generation: u32) -> ThreadKey {
        ThreadKey::new(slot, generation).unwrap()
    }

    fn core() -> Core {
        let mut core = Core::new();
        for thread in [thread(0, 1), thread(1, 2), thread(2, 4), thread(3, 1)] {
            core.bind_thread(thread).unwrap();
        }
        core
    }

    fn spec(source: WaitSourceId, sequence: u64, user_key: u64) -> WaitSpec {
        WaitSpec {
            source,
            interests: 1,
            observed_sequence: sequence,
            user_key,
        }
    }

    fn prepared(start: WaitStart) -> WaitId {
        match start {
            WaitStart::Prepared(wait) => wait,
            WaitStart::Immediate(result) => panic!("unexpected immediate result: {result:?}"),
        }
    }

    #[test]
    fn formal_wait_many_resolves_buffer_and_typed_target_before_registration() {
        let stamp = RevocationStamp::new(9, 4);
        let (table, mut objects, mut core, buffer, _) = formal_fixture(WAIT_RIGHT, stamp, 1, 0);
        // WaitMany 只读取 count 对应的有界前缀；授权窗口可以比本次数组更大。
        objects.byte_count = 2 * WireWaitSpec::BYTE_LEN;
        let wait = prepared(
            prepare_wait_control(
                &table,
                &objects,
                &mut core,
                thread(0, 1),
                wait_request(buffer, 1, Deadline::new(90, 7)),
                Deadline::new(10, 7),
            )
            .unwrap(),
        );
        assert_eq!(objects.reads.get(), 1);
        assert_eq!(core.registration_count(), 1);
        assert_eq!(
            core.commit_wait(wait, Deadline::new(11, 7)).unwrap(),
            WaitCommit::Waiting
        );
        assert_eq!(
            core.publish_readiness(objects.source, 1)
                .unwrap()
                .as_slice(),
            &[wait]
        );
        let result = core.take_result(wait).unwrap();
        assert_eq!(result.user_key, 0x55);
        assert_eq!(result.readiness_sequence, 1);
        assert_eq!(result.readiness, 1);
    }

    #[test]
    fn inline_wait_one_and_single_spec_wait_many_share_the_same_wait_core_semantics() {
        let stamp = RevocationStamp::new(9, 4);
        let (many_table, many_objects, mut many_core, buffer, _) =
            formal_fixture(WAIT_RIGHT, stamp, 1, 0);
        let many_wait = prepared(
            prepare_wait_control(
                &many_table,
                &many_objects,
                &mut many_core,
                thread(0, 1),
                wait_request(buffer, 1, Deadline::new(90, 7)),
                Deadline::new(10, 7),
            )
            .unwrap(),
        );
        assert_eq!(many_objects.reads.get(), 1);
        assert_eq!(
            many_core
                .commit_wait(many_wait, Deadline::new(11, 7))
                .unwrap(),
            WaitCommit::Waiting
        );

        let (one_table, one_objects, mut one_core, _, target) =
            formal_fixture(WAIT_RIGHT, stamp, 1, 0);
        let one_wait = prepared(
            prepare_wait_control(
                &one_table,
                &one_objects,
                &mut one_core,
                thread(0, 1),
                wait_one_request(target, 1, 0, Deadline::new(90, 7)),
                Deadline::new(10, 7),
            )
            .unwrap(),
        );
        assert_eq!(one_objects.reads.get(), 0);
        assert_eq!(
            one_core
                .commit_wait(one_wait, Deadline::new(11, 7))
                .unwrap(),
            WaitCommit::Waiting
        );

        assert_eq!(
            many_core
                .publish_readiness(many_objects.source, 1)
                .unwrap()
                .as_slice(),
            &[many_wait]
        );
        assert_eq!(
            one_core
                .publish_readiness(one_objects.source, 1)
                .unwrap()
                .as_slice(),
            &[one_wait]
        );
        let many_result = many_core.take_result(many_wait).unwrap();
        let one_result = one_core.take_result(one_wait).unwrap();
        assert_eq!(many_result.status, one_result.status);
        assert_eq!(
            many_result.readiness_sequence,
            one_result.readiness_sequence
        );
        assert_eq!(many_result.spec_index, one_result.spec_index);
        assert_eq!(many_result.readiness, one_result.readiness);
        assert_eq!(one_result.readiness, 1);
        assert_eq!(many_result.user_key, 0x55);
        assert_eq!(one_result.user_key, 0);
    }

    #[test]
    fn formal_wait_many_rejects_bad_interest_right_or_record_without_partial_attach() {
        let stamp = RevocationStamp::new(9, 4);
        for (rights, interests, flags, expected) in [
            (Rights::NONE, 1, 0, KernelStatus::OperationDenied),
            (WAIT_RIGHT, 2, 0, KernelStatus::InvalidDescriptor),
            (WAIT_RIGHT, 1, 1, KernelStatus::InvalidDescriptor),
        ] {
            let (table, objects, mut core, buffer, _) =
                formal_fixture(rights, stamp, interests, flags);
            assert_eq!(
                prepare_wait_control(
                    &table,
                    &objects,
                    &mut core,
                    thread(0, 1),
                    wait_request(buffer, 1, Deadline::new(90, 7)),
                    Deadline::new(10, 7),
                ),
                Err(expected)
            );
            assert_eq!(core.registration_count(), 0);
        }
    }

    #[test]
    fn inline_wait_one_rejects_target_policy_before_registration() {
        let stamp = RevocationStamp::new(9, 4);
        for (rights, interests, expected) in [
            (Rights::NONE, 1, KernelStatus::OperationDenied),
            (WAIT_RIGHT, 2, KernelStatus::InvalidDescriptor),
        ] {
            let (table, objects, mut core, _, target) = formal_fixture(rights, stamp, 1, 0);
            assert_eq!(
                prepare_wait_control(
                    &table,
                    &objects,
                    &mut core,
                    thread(0, 1),
                    wait_one_request(target, interests, 0, Deadline::new(90, 7)),
                    Deadline::new(10, 7),
                ),
                Err(expected)
            );
            assert_eq!(objects.reads.get(), 0);
            assert_eq!(core.registration_count(), 0);
        }
    }

    #[test]
    fn expired_wait_is_immediate_and_does_not_read_descriptor() {
        let stamp = RevocationStamp::new(9, 4);
        let (table, objects, mut core, buffer, _) = formal_fixture(WAIT_RIGHT, stamp, 1, 0);
        assert_eq!(
            prepare_wait_control(
                &table,
                &objects,
                &mut core,
                thread(0, 1),
                wait_request(buffer, 1, Deadline::new(10, 7)),
                Deadline::new(10, 7),
            ),
            Ok(WaitStart::Immediate(WaitResult::error(
                KernelStatus::DeadlineExceeded
            )))
        );
        assert_eq!(objects.reads.get(), 0);
        assert_eq!(core.registration_count(), 0);
    }

    #[test]
    fn revoked_wait_target_is_denied_before_registration() {
        let issued = RevocationStamp::new(9, 4);
        let (table, mut objects, mut core, buffer, _) = formal_fixture(WAIT_RIGHT, issued, 1, 0);
        objects.target_revocation = RevocationStamp::new(9, 5);
        assert_eq!(
            prepare_wait_control(
                &table,
                &objects,
                &mut core,
                thread(0, 1),
                wait_request(buffer, 1, Deadline::new(90, 7)),
                Deadline::new(10, 7),
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(core.registration_count(), 0);
    }

    #[test]
    fn thread_generation_must_bind_and_freeze_before_slot_reuse() {
        let mut core = Core::new();
        let old = thread(0, 1);
        let replacement = thread(0, 2);
        assert_eq!(
            core.prepare_wait(old, &[], Deadline::new(50, 3), Deadline::new(10, 3)),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(core.bind_thread(old), Ok(()));
        assert_eq!(core.bind_thread(old), Err(KernelStatus::AlreadyCompleted));
        assert_eq!(
            core.bind_thread(replacement),
            Err(KernelStatus::OperationDenied)
        );

        let wait = prepared(
            core.prepare_wait(old, &[], Deadline::new(50, 3), Deadline::new(10, 3))
                .unwrap(),
        );
        assert_eq!(
            core.commit_wait(wait, Deadline::new(11, 3)).unwrap(),
            WaitCommit::Waiting
        );
        assert_eq!(core.unbind_thread(old), Err(KernelStatus::OperationDenied));
        assert_eq!(core.freeze_thread(old), Ok(()));
        assert_eq!(core.unbind_thread(old), Ok(()));
        assert_eq!(core.take_result(wait), Err(KernelStatus::StaleHandle));
        assert_eq!(core.bind_thread(replacement), Ok(()));
        assert_eq!(
            core.prepare_wait(old, &[], Deadline::new(50, 3), Deadline::new(12, 3)),
            Err(KernelStatus::StaleHandle)
        );
        assert!(matches!(
            core.prepare_wait(replacement, &[], Deadline::new(50, 3), Deadline::new(12, 3)),
            Ok(WaitStart::Prepared(_))
        ));
    }

    #[test]
    fn initial_ready_returns_without_allocating_wait_or_registration() {
        let mut core = core();
        let source = core.create_source().unwrap();
        assert!(core
            .publish_readiness(source, 1)
            .unwrap()
            .as_slice()
            .is_empty());
        let result = core
            .prepare_wait(
                thread(0, 1),
                &[spec(source, 0, 44)],
                Deadline::new(100, 7),
                Deadline::new(10, 7),
            )
            .unwrap();
        assert_eq!(
            result,
            WaitStart::Immediate(WaitResult {
                status: KernelStatus::Success,
                user_key: 44,
                readiness_sequence: 1,
                spec_index: 0,
                readiness: 1,
            })
        );
        assert_eq!(core.registration_count(), 0);
    }

    #[test]
    fn exact_level_consumption_preserves_the_external_sequence() {
        let mut core = core();
        let source = core.create_source().unwrap();

        assert!(core
            .publish_readiness_exact(source, 1, 1)
            .unwrap()
            .as_slice()
            .is_empty());
        assert_eq!(core.source_snapshot(source), Ok((1, 1)));
        assert_eq!(
            core.consume_readiness_exact(source, 2, 1),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(core.source_snapshot(source), Ok((1, 1)));
        core.consume_readiness_exact(source, 1, 1).unwrap();
        assert_eq!(core.source_snapshot(source), Ok((1, 0)));

        assert!(core
            .publish_readiness_exact(source, 2, 1)
            .unwrap()
            .as_slice()
            .is_empty());
        assert_eq!(core.source_snapshot(source), Ok((2, 1)));
        assert_eq!(
            core.publish_readiness_exact(source, 4, 1),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(core.source_snapshot(source), Ok((2, 1)));
    }

    #[test]
    fn terminal_snapshot_is_max_sequence_idempotent_and_destroyable() {
        let mut core = core();
        let source = core.create_source().unwrap();
        core.publish_readiness_exact(source, 1, 1).unwrap();
        core.consume_readiness_exact(source, 1, 1).unwrap();
        let wait = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[WaitSpec {
                    source,
                    interests: 2,
                    observed_sequence: 1,
                    user_key: 91,
                }],
                Deadline::new(50, 3),
                Deadline::new(10, 3),
            )
            .unwrap(),
        );
        assert_eq!(
            core.commit_wait(wait, Deadline::new(11, 3)),
            Ok(WaitCommit::Waiting)
        );

        assert_eq!(
            core.publish_terminal_readiness(source, 2)
                .unwrap()
                .as_slice(),
            &[wait]
        );
        assert_eq!(core.source_snapshot(source), Ok((u64::MAX, 2)));
        assert_eq!(core.registration_count(), 0);
        assert!(core
            .publish_terminal_readiness(source, 2)
            .unwrap()
            .as_slice()
            .is_empty());
        assert_eq!(
            core.publish_terminal_readiness(source, 4),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            core.publish_readiness_exact(source, 2, 1),
            Err(KernelStatus::StalePermit)
        );
        core.preflight_destroy_terminal_source(source, 2).unwrap();
        assert!(core.destroy_source(source).unwrap().as_slice().is_empty());
        assert_eq!(core.source_snapshot(source), Err(KernelStatus::StaleHandle));
    }

    #[test]
    fn readiness_between_registration_and_commit_cannot_be_lost() {
        let mut core = core();
        let source = core.create_source().unwrap();
        let wait = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[spec(source, 0, 55)],
                Deadline::new(100, 7),
                Deadline::new(10, 7),
            )
            .unwrap(),
        );
        assert_eq!(core.registration_count(), 1);

        // Thread 仍 Running/Registering，所以 source 只赢 terminal，不得 enqueue。
        assert!(core
            .publish_readiness(source, 1)
            .unwrap()
            .as_slice()
            .is_empty());
        assert_eq!(
            core.commit_wait(wait, Deadline::new(11, 7)).unwrap(),
            WaitCommit::Immediate(WaitResult {
                status: KernelStatus::Success,
                user_key: 55,
                readiness_sequence: 1,
                spec_index: 0,
                readiness: 1,
            })
        );
        assert_eq!(core.registration_count(), 0);
        assert_eq!(
            core.take_result(wait).unwrap().status,
            KernelStatus::Success
        );
    }

    #[test]
    fn waiting_source_wakes_exact_wait_once() {
        let mut core = core();
        let source = core.create_source().unwrap();
        let wait = prepared(
            core.prepare_wait(
                thread(1, 2),
                &[spec(source, 0, 66)],
                Deadline::new(100, 7),
                Deadline::new(10, 7),
            )
            .unwrap(),
        );
        assert_eq!(
            core.commit_wait(wait, Deadline::new(11, 7)).unwrap(),
            WaitCommit::Waiting
        );
        assert_eq!(
            core.publish_readiness(source, 1).unwrap().as_slice(),
            &[wait]
        );
        assert!(core
            .publish_readiness(source, 1)
            .unwrap()
            .as_slice()
            .is_empty());
        assert_eq!(
            core.cancel_wait(wait, CancelCause::Cancelled),
            Err(KernelStatus::AlreadyCompleted)
        );
        let result = core.take_result(wait).unwrap();
        assert_eq!(result.status, KernelStatus::Success);
        assert_eq!(result.user_key, 66);
        assert_eq!(
            core.cancel_wait(wait, CancelCause::Cancelled),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn cancel_wins_once_over_deadline_and_empty_specs_sleep() {
        let mut core = core();
        let wait = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[],
                Deadline::new(50, 3),
                Deadline::new(10, 3),
            )
            .unwrap(),
        );
        assert_eq!(
            core.commit_wait(wait, Deadline::new(11, 3)).unwrap(),
            WaitCommit::Waiting
        );
        assert_eq!(core.cancel_wait(wait, CancelCause::Cancelled), Ok(true));
        assert!(core.expire_due(Deadline::new(50, 3)).as_slice().is_empty());
        assert_eq!(
            core.take_result(wait).unwrap(),
            WaitResult::error(KernelStatus::Cancelled)
        );
    }

    #[test]
    fn next_deadline_and_expire_due_distinguish_registering_from_waiting() {
        let mut core = core();
        let waiting = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[],
                Deadline::new(40, 3),
                Deadline::new(10, 3),
            )
            .unwrap(),
        );
        assert_eq!(
            core.commit_wait(waiting, Deadline::new(11, 3)).unwrap(),
            WaitCommit::Waiting
        );
        let registering = prepared(
            core.prepare_wait(
                thread(1, 2),
                &[],
                Deadline::new(30, 3),
                Deadline::new(12, 3),
            )
            .unwrap(),
        );
        assert_eq!(core.next_deadline(), Ok(Some(Deadline::new(30, 3))));

        // Registering Thread 仍在内核路径上：到期只保存结果，不进入 ready batch。
        assert!(core.expire_due(Deadline::new(30, 3)).as_slice().is_empty());
        assert_eq!(core.next_deadline(), Ok(Some(Deadline::new(40, 3))));
        assert_eq!(
            core.commit_wait(registering, Deadline::new(31, 3)).unwrap(),
            WaitCommit::Immediate(WaitResult::error(KernelStatus::DeadlineExceeded))
        );
        assert_eq!(
            core.take_result(registering).unwrap().status,
            KernelStatus::DeadlineExceeded
        );

        assert_eq!(core.expire_due(Deadline::new(40, 3)).as_slice(), &[waiting]);
        assert_eq!(core.next_deadline(), Ok(None));
        assert_eq!(
            core.take_result(waiting).unwrap().status,
            KernelStatus::DeadlineExceeded
        );
    }

    #[test]
    fn clock_epoch_transition_expires_old_wait_before_rearming_timer() {
        let mut core = core();
        let old_epoch = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[],
                Deadline::new(50, 3),
                Deadline::new(10, 3),
            )
            .unwrap(),
        );
        let current_epoch = prepared(
            core.prepare_wait(
                thread(1, 2),
                &[],
                Deadline::new(40, 4),
                Deadline::new(10, 4),
            )
            .unwrap(),
        );
        for wait in [old_epoch, current_epoch] {
            assert_eq!(
                core.commit_wait(
                    wait,
                    Deadline::new(11, if wait == old_epoch { 3 } else { 4 })
                )
                .unwrap(),
                WaitCommit::Waiting
            );
        }
        assert_eq!(core.next_deadline(), Err(KernelStatus::ClockEpochMismatch));
        assert_eq!(
            core.expire_due(Deadline::new(12, 4)).as_slice(),
            &[old_epoch]
        );
        assert_eq!(core.next_deadline(), Ok(Some(Deadline::new(40, 4))));
        assert_eq!(
            core.take_result(old_epoch).unwrap().status,
            KernelStatus::ClockEpochMismatch
        );
    }

    #[test]
    fn process_freeze_detaches_wait_without_returning_thread_to_ready_queue() {
        let mut core = core();
        let wait = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[],
                Deadline::new(50, 3),
                Deadline::new(10, 3),
            )
            .unwrap(),
        );
        assert_eq!(
            core.commit_wait(wait, Deadline::new(11, 3)).unwrap(),
            WaitCommit::Waiting
        );
        assert_eq!(
            core.cancel_wait(wait, CancelCause::ProcessFrozen),
            Ok(false)
        );
        assert_eq!(
            core.take_result(wait).unwrap().status,
            KernelStatus::ProcessExiting
        );
    }

    #[test]
    fn registration_exhaustion_and_duplicate_specs_are_effect_free() {
        let mut core: WaitCore<2, 3, 1> = WaitCore::new();
        core.bind_thread(thread(0, 1)).unwrap();
        let first = core.create_source().unwrap();
        let second = core.create_source().unwrap();
        assert_eq!(
            core.prepare_wait(
                thread(0, 1),
                &[spec(first, 0, 1), spec(second, 0, 2)],
                Deadline::new(100, 1),
                Deadline::new(1, 1),
            ),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(core.registration_count(), 0);
        assert_eq!(
            core.prepare_wait(
                thread(0, 1),
                &[spec(first, 0, 1), spec(first, 0, 2)],
                Deadline::new(100, 1),
                Deadline::new(1, 1),
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(core.registration_count(), 0);
        assert!(matches!(
            core.prepare_wait(
                thread(0, 1),
                &[spec(first, 0, 1)],
                Deadline::new(100, 1),
                Deadline::new(1, 1),
            ),
            Ok(WaitStart::Prepared(_))
        ));
    }

    #[test]
    fn source_death_wakes_waiter_before_generation_reuse() {
        let mut core = core();
        let source = core.create_source().unwrap();
        let wait = prepared(
            core.prepare_wait(
                thread(2, 4),
                &[spec(source, 0, 77)],
                Deadline::new(100, 5),
                Deadline::new(1, 5),
            )
            .unwrap(),
        );
        core.commit_wait(wait, Deadline::new(2, 5)).unwrap();
        assert_eq!(core.destroy_source(source).unwrap().as_slice(), &[wait]);
        assert_eq!(
            core.take_result(wait).unwrap().status,
            KernelStatus::ProviderDead
        );
        assert_eq!(
            core.publish_readiness(source, 1),
            Err(KernelStatus::StaleHandle)
        );
        let replacement = core.create_source().unwrap();
        assert_eq!(replacement.slot, source.slot);
        assert_eq!(replacement.generation, source.generation + 1);
    }

    #[test]
    fn deadline_epoch_is_part_of_wait_authority() {
        let mut core = core();
        assert_eq!(
            core.prepare_wait(
                thread(0, 1),
                &[],
                Deadline::new(100, 8),
                Deadline::new(1, 7),
            ),
            Err(KernelStatus::ClockEpochMismatch)
        );
        assert_eq!(
            core.prepare_wait(thread(0, 1), &[], Deadline::new(1, 7), Deadline::new(1, 7),),
            Ok(WaitStart::Immediate(WaitResult::error(
                KernelStatus::DeadlineExceeded
            )))
        );
    }
}
