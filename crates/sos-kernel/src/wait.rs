//! ScriptOS 唯一的内核 wait core 机制。
//!
//! 本模块不解释 Endpoint/Invocation/Process 等业务对象，也不保存用户 VA。各 typed
//! object 的 arena 把自身 readiness facet 映射为 generational [`WaitSourceId`]；
//! Thread 在同一个 wait/lifecycle gate 内完成 prepare → register → recheck → Waiting。
//! 当前实现是可独立 host test 的单 gate 状态机；SMP 阶段必须给这同一状态机加锁/
//! 原子化，不能另写一个快路径。

use core::mem::MaybeUninit;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// Exact vacant slot selected under the caller's mutation gate. No source is allocated until
/// commit; the same WaitCore must remain unchanged between preparation and commit.
#[must_use]
pub(crate) struct PreparedWaitSource {
    source: WaitSourceId,
}

/// Exact pair of distinct vacant slots selected without mutating the source table.
#[must_use]
pub(crate) struct PreparedWaitSourcePair {
    first: WaitSourceId,
    second: WaitSourceId,
}

impl SourceSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

/// `u64::MAX` belongs only to a typed Terminal snapshot, never an ordinary publication.
fn next_ordinary_sequence(sequence: u64) -> Result<u64, KernelStatus> {
    match sequence.checked_add(1) {
        Some(next) if next < u64::MAX => Ok(next),
        _ => Err(KernelStatus::ResourceExhausted),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WaitState {
    Idle,
    Registering,
    Waiting,
    Terminal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PreparedWaitFreezeEntry {
    slot: usize,
    owner: ThreadKey,
    state: WaitState,
    active: WaitId,
    next_generation: u32,
    registration_count: usize,
    registration_sources: [WaitSourceId; MAX_WAIT_SPECS as usize],
    detach: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WaitFreezeBatchKind {
    Fresh,
    Replay,
}

/// Short-lived, move-only proof for one exact D90 Thread set.  It is neither an ABI object nor a
/// persistent WaitCore phase: an outer lifecycle transaction must revalidate it immediately
/// before its first mutation and consume it under the same joint gate.
#[must_use = "a prepared wait freeze batch must be revalidated and consumed by D90"]
pub(crate) struct PreparedWaitFreezeBatch<const THREADS: usize> {
    entries: [Option<PreparedWaitFreezeEntry>; THREADS],
    count: usize,
    kind: WaitFreezeBatchKind,
}

impl<const THREADS: usize> PreparedWaitFreezeBatch<THREADS> {
    pub(crate) fn assert_unconsumed(&self) {
        assert!(self.entries[..self.count].iter().all(Option::is_some));
    }

    pub(crate) const fn len(&self) -> usize {
        self.count
    }

    pub(crate) fn contains_thread(&self, thread: ThreadKey) -> bool {
        self.entries[..self.count]
            .iter()
            .flatten()
            .any(|entry| entry.owner == thread)
    }

    pub(crate) fn active_wait(&self, thread: ThreadKey) -> Option<WaitId> {
        self.entries[..self.count]
            .iter()
            .flatten()
            .find(|entry| entry.owner == thread && entry.detach)
            .map(|entry| entry.active)
    }

    pub(crate) fn pending_waits(&self) -> impl Iterator<Item = (ThreadKey, WaitId)> + '_ {
        self.entries[..self.count]
            .iter()
            .flatten()
            .filter(|entry| entry.detach)
            .map(|entry| (entry.owner, entry.active))
    }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

    /// Copy an exact readiness projection without constructing a second batch value.  Formal
    /// scratch producers use this field-wise path so the wake proof stays in its final slot.
    pub(crate) fn copy_from_exact(&mut self, other: &Self) {
        assert!(other.count <= THREADS);
        self.count = other.count;
        for index in 0..THREADS {
            self.waits[index] = other.waits[index];
        }
    }

    fn push(&mut self, wait: WaitId) {
        debug_assert!(self.count < THREADS);
        self.waits[self.count] = wait;
        self.count += 1;
    }

    pub(crate) fn push_for_projection(&mut self, wait: WaitId) {
        self.push(wait);
    }

    #[cfg(test)]
    pub(crate) fn push_for_test(&mut self, wait: WaitId) {
        self.push(wait);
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

/// Short-lived proof that one exact wait has a terminal result ready to consume.
///
/// This is deliberately produced only by `WaitCore`; it is not a durable receipt or
/// capability.  Keeping the owner and next generation in the proof makes the cleanup
/// operation local and infallible after the read-only preflight.
pub(crate) struct PreparedWaitResult {
    wait: WaitId,
    owner: ThreadKey,
    next_generation: u32,
    result: WaitResult,
}

impl PreparedWaitResult {
    pub(crate) const fn wait(&self) -> WaitId {
        self.wait
    }

    pub(crate) const fn owner(&self) -> ThreadKey {
        self.owner
    }

    pub(crate) const fn next_generation(&self) -> u32 {
        self.next_generation
    }

    pub(crate) const fn result(&self) -> WaitResult {
        self.result
    }
}

/// Read-only result of one wait-event simulation.  This is deliberately not a
/// `PreparedWaitResult`: the shadow state used to calculate it is not the live terminal entry.
/// The live token is created only after the real event has crossed its mutation gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WaitEventPreviewWake {
    wait: WaitId,
    owner: ThreadKey,
    next_generation: u32,
    result: WaitResult,
}

impl WaitEventPreviewWake {
    pub(crate) const fn wait(self) -> WaitId {
        self.wait
    }

    pub(crate) const fn owner(self) -> ThreadKey {
        self.owner
    }

    pub(crate) const fn next_generation(self) -> u32 {
        self.next_generation
    }

    pub(crate) const fn result(self) -> WaitResult {
        self.result
    }
}

/// The only event kinds admitted by the joint wait preview.  `DestroySource` deliberately has
/// no caller-provided result: source death always resolves pending waits as `ProviderDead` and
/// advances or retires the exact source generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WaitEvent {
    PublishReadiness {
        source: WaitSourceId,
        readiness: u32,
        terminal: bool,
    },
    ObserveTerminalSnapshot {
        source: WaitSourceId,
        readiness: u32,
    },
    DestroySource {
        source: WaitSourceId,
    },
}

impl WaitEvent {
    const fn source(self) -> WaitSourceId {
        match self {
            Self::PublishReadiness { source, .. }
            | Self::ObserveTerminalSnapshot { source, .. }
            | Self::DestroySource { source } => source,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PreparedWaitEvent {
    event: WaitEvent,
    before: SourceSlot,
    after: SourceSlot,
}

/// Short-lived, move-only proof for one canonical sequence of readiness publications and source
/// destruction events.  It binds source ABA identity, source state transitions, exact future
/// WaitIds and their future results.  No authority or queue is retained after this transaction.
#[must_use = "a wait-event preview must be committed under the same wait gate"]
#[derive(PartialEq, Eq)]
pub(crate) struct PreparedWaitEventBatch<const THREADS: usize, const EVENTS: usize> {
    events: [Option<PreparedWaitEvent>; EVENTS],
    event_count: usize,
    excluded_threads: [ThreadKey; THREADS],
    excluded_thread_count: usize,
    after_prepared_freeze: bool,
    wakes: WakeBatch<THREADS>,
    entries: [Option<WaitEventPreviewWake>; THREADS],
    count: usize,
}

impl<const THREADS: usize, const EVENTS: usize> PreparedWaitEventBatch<THREADS, EVENTS> {
    pub(crate) const fn wakes(&self) -> &WakeBatch<THREADS> {
        &self.wakes
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = WaitEventPreviewWake> + '_ {
        self.entries[..self.count].iter().copied().flatten()
    }
}

/// Existing readiness-only users are a semantic view over the same event engine, not a second
/// preview path.
pub(crate) type PreparedReadinessBatch<const THREADS: usize, const EVENTS: usize> =
    PreparedWaitEventBatch<THREADS, EVENTS>;

/// Existing readiness-only consumers retain their vocabulary while observing the same preview
/// wake produced by the joint event engine.
pub(crate) type ReadinessPreviewWake = WaitEventPreviewWake;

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

    pub(crate) fn init_in_place(out: &mut MaybeUninit<Self>) {
        let this = out.as_mut_ptr();
        // SAFETY: every fixed-capacity slot is initialized exactly once before publication.
        unsafe {
            let waits = core::ptr::addr_of_mut!((*this).waits).cast::<WaitEntry>();
            let sources = core::ptr::addr_of_mut!((*this).sources).cast::<SourceSlot>();
            let registrations =
                core::ptr::addr_of_mut!((*this).registrations).cast::<Registration>();
            for index in 0..THREADS {
                waits.add(index).write(WaitEntry::fresh());
            }
            for index in 0..SOURCES {
                sources.add(index).write(SourceSlot::fresh());
            }
            for index in 0..REGISTRATIONS {
                registrations.add(index).write(Registration::vacant());
            }
        }
    }

    /// Capture the exact active-registration set for one WaitEntry in canonical `spec_index`
    /// order. The physical registration arena order carries no authority: every active record for
    /// this Thread slot must name the exact active WaitId, use a unique in-range spec index, and
    /// repeat the source already sealed in that WaitEntry spec.
    fn canonical_registration_shape(
        &self,
        entry: WaitEntry,
        pending: bool,
    ) -> Result<([WaitSourceId; MAX_WAIT_SPECS as usize], usize), KernelStatus> {
        let spec_count = entry.spec_count as usize;
        if spec_count > MAX_WAIT_SPECS as usize {
            return Err(KernelStatus::StalePermit);
        }
        let mut sources = [WaitSourceId::INVALID; MAX_WAIT_SPECS as usize];
        let mut count = 0usize;
        for registration in self.registrations.iter().filter(|registration| {
            registration.active && registration.wait.thread.slot == entry.owner.slot
        }) {
            if registration.wait != entry.active {
                return Err(KernelStatus::StalePermit);
            }
            let spec_index = registration.spec_index as usize;
            if spec_index >= spec_count
                || sources[spec_index] != WaitSourceId::INVALID
                || registration.source != entry.specs[spec_index].source
            {
                return Err(KernelStatus::StalePermit);
            }
            self.locate_source(registration.source)
                .map_err(|_| KernelStatus::StalePermit)?;
            sources[spec_index] = registration.source;
            count += 1;
        }

        let expected_count = if pending { spec_count } else { 0 };
        if count != expected_count
            || sources[..expected_count]
                .iter()
                .enumerate()
                .any(|(index, source)| *source != entry.specs[index].source)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok((sources, count))
    }

    fn prepare_wait_freeze_batch<const BATCH: usize>(
        &self,
        threads: &[ThreadKey],
        kind: WaitFreezeBatchKind,
    ) -> Result<PreparedWaitFreezeBatch<BATCH>, KernelStatus> {
        if threads.is_empty() || threads.len() > BATCH {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut entries = [None; BATCH];
        for (index, thread) in threads.iter().copied().enumerate() {
            if threads[..index].contains(&thread) {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let slot = self.locate_bound_thread(thread)?;
            let entry = self.waits[slot];
            let pending = matches!(entry.state, WaitState::Registering | WaitState::Waiting);
            if kind == WaitFreezeBatchKind::Replay && pending {
                return Err(KernelStatus::WouldBlock);
            }
            if pending && (entry.active.thread != thread || entry.active.generation == 0) {
                return Err(KernelStatus::StalePermit);
            }
            let (registration_sources, registration_count) =
                self.canonical_registration_shape(entry, pending)?;
            entries[index] = Some(PreparedWaitFreezeEntry {
                slot,
                owner: thread,
                state: entry.state,
                active: entry.active,
                next_generation: entry.next_generation,
                registration_count,
                registration_sources,
                detach: pending,
            });
        }
        Ok(PreparedWaitFreezeBatch {
            entries,
            count: threads.len(),
            kind,
        })
    }

    unsafe fn prepare_wait_freeze_batch_into<const BATCH: usize>(
        &self,
        threads: &[ThreadKey],
        kind: WaitFreezeBatchKind,
        output: *mut PreparedWaitFreezeBatch<BATCH>,
    ) -> Result<(), KernelStatus> {
        if threads.is_empty() || threads.len() > BATCH {
            return Err(KernelStatus::InvalidDescriptor);
        }
        core::ptr::addr_of_mut!((*output).entries).write([None; BATCH]);
        core::ptr::addr_of_mut!((*output).count).write(threads.len());
        core::ptr::addr_of_mut!((*output).kind).write(kind);
        let entries = core::ptr::addr_of_mut!((*output).entries);
        for (index, thread) in threads.iter().copied().enumerate() {
            if threads[..index].contains(&thread) {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let slot = self.locate_bound_thread(thread)?;
            let entry = self.waits[slot];
            let pending = matches!(entry.state, WaitState::Registering | WaitState::Waiting);
            if kind == WaitFreezeBatchKind::Replay && pending {
                return Err(KernelStatus::WouldBlock);
            }
            if pending && (entry.active.thread != thread || entry.active.generation == 0) {
                return Err(KernelStatus::StalePermit);
            }
            let (registration_sources, registration_count) =
                self.canonical_registration_shape(entry, pending)?;
            core::ptr::addr_of_mut!((*entries)[index]).write(Some(PreparedWaitFreezeEntry {
                slot,
                owner: thread,
                state: entry.state,
                active: entry.active,
                next_generation: entry.next_generation,
                registration_count,
                registration_sources,
                detach: pending,
            }));
        }
        Ok(())
    }

    /// Effect-free Fresh D90 preflight for the exact lifecycle Thread set.  Every key must be
    /// bound to the same WaitCore slot/generation; no process-wide scan or caller-supplied WaitId
    /// participates in the decision.
    pub(crate) fn preflight_freeze_threads_exact<const BATCH: usize>(
        &self,
        threads: &[ThreadKey],
    ) -> Result<PreparedWaitFreezeBatch<BATCH>, KernelStatus> {
        let mut output = core::mem::MaybeUninit::uninit();
        unsafe {
            self.prepare_wait_freeze_batch_into(
                threads,
                WaitFreezeBatchKind::Fresh,
                output.as_mut_ptr(),
            )?;
            Ok(output.assume_init())
        }
    }

    /// Replay observes only an already non-pending exact set.  Registering/Waiting means the
    /// published lifecycle fact and WaitCore disagree, so replay fails closed without mutation.
    pub(crate) fn observe_frozen_threads_exact<const BATCH: usize>(
        &self,
        threads: &[ThreadKey],
    ) -> Result<PreparedWaitFreezeBatch<BATCH>, KernelStatus> {
        let mut output = core::mem::MaybeUninit::uninit();
        unsafe {
            self.prepare_wait_freeze_batch_into(
                threads,
                WaitFreezeBatchKind::Replay,
                output.as_mut_ptr(),
            )?;
            Ok(output.assume_init())
        }
    }

    pub(crate) unsafe fn preflight_freeze_threads_exact_into<const BATCH: usize>(
        &self,
        threads: &[ThreadKey],
        output: *mut PreparedWaitFreezeBatch<BATCH>,
    ) -> Result<(), KernelStatus> {
        self.prepare_wait_freeze_batch_into(threads, WaitFreezeBatchKind::Fresh, output)
    }

    pub(crate) unsafe fn observe_frozen_threads_exact_into<const BATCH: usize>(
        &self,
        threads: &[ThreadKey],
        output: *mut PreparedWaitFreezeBatch<BATCH>,
    ) -> Result<(), KernelStatus> {
        self.prepare_wait_freeze_batch_into(threads, WaitFreezeBatchKind::Replay, output)
    }

    /// Final effect-free gate used by the outer D90 composite immediately before its first
    /// mutation.  It checks the exact saved slots rather than locating or rescanning by process.
    pub(crate) fn revalidate_prepared_freeze_batch<const BATCH: usize>(
        &self,
        prepared: &PreparedWaitFreezeBatch<BATCH>,
    ) -> Result<(), KernelStatus> {
        for saved in prepared.entries[..prepared.count].iter().flatten() {
            let Some(entry) = self.waits.get(saved.slot).copied() else {
                return Err(KernelStatus::StalePermit);
            };
            if entry.owner != saved.owner
                || entry.state != saved.state
                || entry.active != saved.active
                || entry.next_generation != saved.next_generation
            {
                return Err(KernelStatus::StalePermit);
            }
            let pending = matches!(entry.state, WaitState::Registering | WaitState::Waiting);
            let (registration_sources, registration_count) =
                self.canonical_registration_shape(entry, pending)?;
            if registration_count != saved.registration_count
                || registration_sources != saved.registration_sources
                || saved.detach
                    != matches!(saved.state, WaitState::Registering | WaitState::Waiting)
                || (prepared.kind == WaitFreezeBatchKind::Replay && saved.detach)
            {
                return Err(KernelStatus::StalePermit);
            }
        }
        Ok(())
    }

    /// Infallible Fresh D90 half.  The caller already passed
    /// [`Self::revalidate_prepared_freeze_batch`] under the joint gate.  Pending entries become
    /// the exact ProcessExiting terminal and detach their saved WaitId; Idle/Terminal are no-ops.
    pub(crate) fn commit_prepared_freeze_batch_in_place<const BATCH: usize>(
        &mut self,
        prepared: &mut PreparedWaitFreezeBatch<BATCH>,
    ) {
        assert_eq!(prepared.kind, WaitFreezeBatchKind::Fresh);
        assert!(prepared.entries[..prepared.count]
            .iter()
            .all(Option::is_some));
        // This is the infallible half of D90.  Repeat the complete saved-slot and canonical
        // registration proof directly so no fallible lookup or Result-producing revalidation can
        // run after an earlier slot has detached.
        for saved in prepared.entries[..prepared.count].iter().flatten() {
            assert!(saved.slot < THREADS);
            let entry = self.waits[saved.slot];
            assert_eq!(entry.owner, saved.owner);
            assert_eq!(entry.state, saved.state);
            assert_eq!(entry.active, saved.active);
            assert_eq!(entry.next_generation, saved.next_generation);
            let pending = matches!(entry.state, WaitState::Registering | WaitState::Waiting);
            assert_eq!(saved.detach, pending);
            assert!(!(prepared.kind == WaitFreezeBatchKind::Replay && saved.detach));

            let spec_count = entry.spec_count as usize;
            assert!(spec_count <= MAX_WAIT_SPECS as usize);
            let mut sources = [WaitSourceId::INVALID; MAX_WAIT_SPECS as usize];
            let mut count = 0usize;
            for registration in self.registrations.iter().filter(|registration| {
                registration.active && registration.wait.thread.slot == entry.owner.slot
            }) {
                assert_eq!(registration.wait, entry.active);
                let spec_index = registration.spec_index as usize;
                assert!(spec_index < spec_count);
                assert_eq!(sources[spec_index], WaitSourceId::INVALID);
                assert_eq!(registration.source, entry.specs[spec_index].source);
                let source_slot = registration.source.slot as usize;
                assert!(registration.source.generation != 0 && source_slot < SOURCES);
                assert!(matches!(
                    self.sources[source_slot],
                    SourceSlot::Live { generation, .. }
                        if generation == registration.source.generation
                ));
                sources[spec_index] = registration.source;
                count += 1;
            }
            let expected_count = if pending { spec_count } else { 0 };
            assert_eq!(count, expected_count);
            for (index, source) in sources[..expected_count].iter().enumerate() {
                assert_eq!(*source, entry.specs[index].source);
            }
            assert_eq!(saved.registration_count, count);
            assert_eq!(saved.registration_sources, sources);
        }
        for saved in prepared.entries[..prepared.count].iter().flatten() {
            let entry = &mut self.waits[saved.slot];
            assert_eq!(entry.owner, saved.owner);
            assert_eq!(entry.state, saved.state);
            assert_eq!(entry.active, saved.active);
            assert_eq!(entry.next_generation, saved.next_generation);
            if !saved.detach {
                continue;
            }
            entry.state = WaitState::Terminal;
            entry.result = WaitResult::error(KernelStatus::ProcessExiting);
            self.detach(saved.active);
        }
        for saved in &mut prepared.entries[..prepared.count] {
            let _ = saved
                .take()
                .expect("prepared freeze prefix must be consumed");
        }
    }

    /// Host/legacy value wrapper. Formal terminal continuation uses the in-place form above so
    /// the large freeze proof never crosses a post-switch call boundary by value.
    pub(crate) fn commit_prepared_freeze_batch<const BATCH: usize>(
        &mut self,
        mut prepared: PreparedWaitFreezeBatch<BATCH>,
    ) {
        self.commit_prepared_freeze_batch_in_place(&mut prepared);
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
                return Err(KernelStatus::OperationDenied);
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

    #[cfg(test)]
    pub(crate) fn force_live_source(&mut self, source: WaitSourceId) {
        let slot = source.slot as usize;
        assert!(source.generation != 0 && slot < SOURCES);
        self.sources[slot] = SourceSlot::Live {
            generation: source.generation,
            readiness: 0,
            sequence: 0,
        };
    }

    pub fn create_source(&mut self) -> Result<WaitSourceId, KernelStatus> {
        let prepared = self.preflight_create_source()?;
        Ok(self.commit_create_source(prepared))
    }

    pub(crate) fn preflight_create_source(&self) -> Result<PreparedWaitSource, KernelStatus> {
        let slot = self
            .sources
            .iter()
            .position(|source| matches!(source, SourceSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let generation = match self.sources[slot] {
            SourceSlot::Vacant { next_generation } => next_generation,
            SourceSlot::Live { .. } | SourceSlot::Retired => unreachable!(),
        };
        Ok(PreparedWaitSource {
            source: WaitSourceId {
                slot: slot as u32,
                generation,
            },
        })
    }

    pub(crate) fn commit_create_source(&mut self, prepared: PreparedWaitSource) -> WaitSourceId {
        let source = prepared.source;
        assert_eq!(
            self.sources[source.slot as usize],
            SourceSlot::Vacant {
                next_generation: source.generation,
            }
        );
        self.sources[source.slot as usize] = SourceSlot::Live {
            generation: source.generation,
            readiness: 0,
            sequence: 0,
        };
        source
    }

    pub(crate) fn preflight_create_source_pair(
        &self,
    ) -> Result<PreparedWaitSourcePair, KernelStatus> {
        let mut vacant =
            self.sources
                .iter()
                .enumerate()
                .filter_map(|(slot, source)| match source {
                    SourceSlot::Vacant { next_generation } => Some(WaitSourceId {
                        slot: slot as u32,
                        generation: *next_generation,
                    }),
                    SourceSlot::Live { .. } | SourceSlot::Retired => None,
                });
        let first = vacant.next().ok_or(KernelStatus::ResourceExhausted)?;
        let second = vacant.next().ok_or(KernelStatus::ResourceExhausted)?;
        Ok(PreparedWaitSourcePair { first, second })
    }

    /// Commits a pair prepared against this unchanged core. Both slots are checked before
    /// either is written, so no partial pair can be published.
    pub(crate) fn commit_create_source_pair(
        &mut self,
        prepared: PreparedWaitSourcePair,
    ) -> (WaitSourceId, WaitSourceId) {
        let first_slot = prepared.first.slot as usize;
        let second_slot = prepared.second.slot as usize;
        assert_ne!(first_slot, second_slot);
        for source in [prepared.first, prepared.second] {
            assert_eq!(
                self.sources[source.slot as usize],
                SourceSlot::Vacant {
                    next_generation: source.generation,
                }
            );
        }
        for source in [prepared.first, prepared.second] {
            self.sources[source.slot as usize] = SourceSlot::Live {
                generation: source.generation,
                readiness: 0,
                sequence: 0,
            };
        }
        (prepared.first, prepared.second)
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
            SourceSlot::Live { sequence, .. } => next_ordinary_sequence(sequence)?,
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
            SourceSlot::Live { sequence, .. } => next_ordinary_sequence(sequence).map(|_| ()),
            SourceSlot::Vacant { .. } | SourceSlot::Retired => unreachable!(),
        }
    }

    /// Simulate one canonical group of wait events without changing the live core.  Events are
    /// applied in caller-provided order.  A Registering waiter which would be terminalized is
    /// rejected: only an already committed Waiting registration may enter the future WakeBatch.
    pub(crate) fn preflight_wait_event_batch<const EVENTS: usize>(
        &self,
        events: &[WaitEvent],
    ) -> Result<PreparedWaitEventBatch<THREADS, EVENTS>, KernelStatus> {
        self.preflight_wait_event_batch_after_freeze(events, &[])
    }

    /// Iterator adapter for typed producers that already retain a canonical fixed-capacity
    /// projection. This avoids materializing a duplicate event array beside their prepared token.
    pub(crate) fn preflight_wait_event_batch_iter<const EVENTS: usize, I>(
        &self,
        events: I,
    ) -> Result<PreparedWaitEventBatch<THREADS, EVENTS>, KernelStatus>
    where
        I: IntoIterator<Item = WaitEvent>,
        I::IntoIter: ExactSizeIterator,
    {
        self.preflight_wait_event_batch_inner(events, &[])
    }

    /// Preview wait events after an outer lifecycle transaction freezes the supplied exact
    /// ThreadKeys.  Matching Registering/Waiting entries are simulated as ProcessFrozen and
    /// detached before the first event; a different generation in the same slot is not excluded.
    pub(crate) fn preflight_wait_event_batch_after_freeze<const EVENTS: usize>(
        &self,
        events: &[WaitEvent],
        frozen_threads: &[ThreadKey],
    ) -> Result<PreparedWaitEventBatch<THREADS, EVENTS>, KernelStatus> {
        self.preflight_wait_event_batch_inner(events.iter().copied(), frozen_threads)
    }

    /// Preview events against an exact freeze observation. The full freeze proof remains owned by
    /// the outer lifecycle token; this event token retains only the post-freeze mechanical
    /// projection needed after that freeze commits. The outer composite must revalidate both
    /// tokens together immediately before its first mutation.
    pub(crate) fn preflight_wait_event_batch_after_prepared_freeze<
        const EVENTS: usize,
        const BATCH: usize,
    >(
        &self,
        events: &[WaitEvent],
        prepared: &PreparedWaitFreezeBatch<BATCH>,
    ) -> Result<PreparedWaitEventBatch<THREADS, EVENTS>, KernelStatus> {
        let mut output =
            core::mem::MaybeUninit::<PreparedWaitEventBatch<THREADS, EVENTS>>::uninit();
        unsafe {
            self.preflight_wait_event_batch_after_prepared_freeze_into(
                events,
                prepared,
                output.as_mut_ptr(),
            )?;
            Ok(output.assume_init())
        }
    }

    /// Direct-output variant used by the formal terminal scratch.  The canonical event engine
    /// remains shared with host callers; the destination is written only after the complete
    /// preview has passed.
    pub(crate) unsafe fn preflight_wait_event_batch_after_prepared_freeze_into<
        const EVENTS: usize,
        const BATCH: usize,
    >(
        &self,
        events: &[WaitEvent],
        prepared: &PreparedWaitFreezeBatch<BATCH>,
        output: *mut PreparedWaitEventBatch<THREADS, EVENTS>,
    ) -> Result<(), KernelStatus> {
        self.revalidate_prepared_freeze_batch(prepared)?;
        if prepared.count > THREADS {
            return Err(KernelStatus::ResourceExhausted);
        }
        let mut frozen_threads = [ThreadKey::INVALID; THREADS];
        for (index, entry) in prepared.entries[..prepared.count]
            .iter()
            .copied()
            .enumerate()
        {
            let entry = entry.ok_or(KernelStatus::StalePermit)?;
            frozen_threads[index] = entry.owner;
        }
        self.preflight_wait_event_batch_inner_into(
            events.iter().copied(),
            &frozen_threads[..prepared.count],
            output,
        )?;
        (*output).after_prepared_freeze = true;
        Ok(())
    }

    /// Re-run a strict event preview from its own canonical events immediately before an outer
    /// composite performs its first mutation. The supplied freeze proof is revalidated first;
    /// then every saved source transition, excluded/frozen identity, future result and WakeBatch
    /// must be field-for-field equivalent to the fresh preview. This is observation only.
    pub(crate) fn revalidate_wait_event_batch_after_prepared_freeze<
        const EVENTS: usize,
        const BATCH: usize,
    >(
        &self,
        prepared_events: &PreparedWaitEventBatch<THREADS, EVENTS>,
        prepared_freeze: &PreparedWaitFreezeBatch<BATCH>,
    ) -> Result<(), KernelStatus> {
        if !prepared_events.after_prepared_freeze
            || prepared_events.event_count > EVENTS
            || prepared_events.count > THREADS
            || prepared_events.excluded_thread_count > THREADS
        {
            return Err(KernelStatus::StalePermit);
        }
        self.revalidate_prepared_freeze_batch(prepared_freeze)
            .map_err(|_| KernelStatus::StalePermit)?;

        if prepared_events.excluded_thread_count != prepared_freeze.count {
            return Err(KernelStatus::StalePermit);
        }
        for index in 0..prepared_freeze.count {
            let entry = prepared_freeze.entries[index].ok_or(KernelStatus::StalePermit)?;
            if prepared_events.excluded_threads[index] != entry.owner {
                return Err(KernelStatus::StalePermit);
            }
        }
        let mut terminated = [false; THREADS];
        for (slot, entry) in self.waits.iter().copied().enumerate() {
            if matches!(entry.state, WaitState::Registering | WaitState::Waiting)
                && prepared_freeze
                    .entries
                    .iter()
                    .take(prepared_freeze.count)
                    .flatten()
                    .any(|frozen| frozen.owner == entry.owner)
            {
                terminated[slot] = true;
            }
        }
        for (registration_index, registration) in self.registrations.iter().enumerate() {
            if !registration.active {
                continue;
            }
            let wait_slot = self.locate_wait(registration.wait)?;
            let entry = self.waits[wait_slot];
            if !terminated[wait_slot]
                && !matches!(entry.state, WaitState::Registering | WaitState::Waiting)
            {
                return Err(KernelStatus::StalePermit);
            }
            if registration.spec_index >= entry.spec_count
                || entry.specs[registration.spec_index as usize].source != registration.source
                || self.registrations[..registration_index]
                    .iter()
                    .any(|previous| {
                        previous.active
                            && previous.wait == registration.wait
                            && previous.spec_index == registration.spec_index
                    })
            {
                return Err(KernelStatus::StalePermit);
            }
        }
        let mut seen_sources = [WaitSourceId::INVALID; EVENTS];
        let mut wake_count = 0usize;
        for index in 0..prepared_events.event_count {
            let prepared_event = prepared_events.events[index].ok_or(KernelStatus::StalePermit)?;
            let event = prepared_event.event;
            let source = event.source();
            if seen_sources[..index].contains(&source) {
                return Err(KernelStatus::InvalidDescriptor);
            }
            seen_sources[index] = source;
            let source_slot = self.locate_source(source)?;
            let before = self.sources[source_slot];
            let (after, publish_snapshot, event_is_idempotent) = match event {
                WaitEvent::PublishReadiness {
                    readiness,
                    terminal,
                    ..
                } => {
                    if terminal && readiness == 0 {
                        return Err(KernelStatus::InvalidDescriptor);
                    }
                    let SourceSlot::Live {
                        sequence,
                        readiness: before_readiness,
                        ..
                    } = before
                    else {
                        unreachable!()
                    };
                    if terminal && sequence == u64::MAX {
                        if before_readiness != readiness
                            || self.registrations.iter().any(|registration| {
                                registration.active && registration.source == source
                            })
                        {
                            return Err(KernelStatus::StalePermit);
                        }
                        (before, Some((u64::MAX, readiness, terminal)), true)
                    } else {
                        let after_sequence = if terminal {
                            u64::MAX
                        } else {
                            next_ordinary_sequence(sequence)?
                        };
                        (
                            SourceSlot::Live {
                                generation: source.generation,
                                readiness,
                                sequence: after_sequence,
                            },
                            Some((after_sequence, readiness, terminal)),
                            false,
                        )
                    }
                }
                WaitEvent::ObserveTerminalSnapshot { readiness, .. } => {
                    if readiness == 0 {
                        return Err(KernelStatus::InvalidDescriptor);
                    }
                    let SourceSlot::Live {
                        sequence,
                        readiness: found_readiness,
                        ..
                    } = before
                    else {
                        unreachable!()
                    };
                    if sequence != u64::MAX
                        || found_readiness != readiness
                        || self.registrations.iter().any(|registration| {
                            registration.active && registration.source == source
                        })
                    {
                        return Err(KernelStatus::StalePermit);
                    }
                    (before, None, true)
                }
                WaitEvent::DestroySource { .. } => (
                    if source.generation == u32::MAX {
                        SourceSlot::Retired
                    } else {
                        SourceSlot::Vacant {
                            next_generation: source.generation + 1,
                        }
                    },
                    None,
                    false,
                ),
            };
            if prepared_event.before != before || prepared_event.after != after {
                return Err(KernelStatus::StalePermit);
            }
            if !event_is_idempotent {
                for registration in self.registrations.iter() {
                    if !registration.active || registration.source != source {
                        continue;
                    }
                    let wait_slot = self.locate_wait(registration.wait)?;
                    if terminated[wait_slot] {
                        continue;
                    }
                    let entry = self.waits[wait_slot];
                    if !matches!(entry.state, WaitState::Registering | WaitState::Waiting)
                        || registration.spec_index >= entry.spec_count
                    {
                        return Err(KernelStatus::StalePermit);
                    }
                    let spec = entry.specs[registration.spec_index as usize];
                    let result = match publish_snapshot {
                        Some((sequence, readiness, terminal)) => {
                            if !terminal
                                && readiness & spec.interests == 0
                                && sequence == spec.observed_sequence
                            {
                                continue;
                            }
                            WaitResult::ready(
                                spec,
                                sequence,
                                readiness,
                                registration.spec_index as usize,
                            )
                        }
                        None => WaitResult::error(KernelStatus::ProviderDead),
                    };
                    if entry.state == WaitState::Registering {
                        return Err(KernelStatus::OperationDenied);
                    }
                    if wake_count >= prepared_events.count
                        || prepared_events.entries[wake_count]
                            != Some(WaitEventPreviewWake {
                                wait: registration.wait,
                                owner: entry.owner,
                                next_generation: entry.next_generation,
                                result,
                            })
                        || prepared_events.wakes.as_slice().get(wake_count)
                            != Some(&registration.wait)
                    {
                        return Err(KernelStatus::StalePermit);
                    }
                    wake_count += 1;
                    terminated[wait_slot] = true;
                }
            }
        }
        if wake_count != prepared_events.count
            || prepared_events.wakes.as_slice().len() != prepared_events.count
            || prepared_events.entries[..prepared_events.count]
                .iter()
                .any(Option::is_none)
            || prepared_events.entries[prepared_events.count..]
                .iter()
                .any(Option::is_some)
            || prepared_events.events[prepared_events.event_count..]
                .iter()
                .any(Option::is_some)
            || prepared_events.excluded_threads[prepared_events.excluded_thread_count..]
                .iter()
                .any(|thread| *thread != ThreadKey::INVALID)
            || prepared_events.wakes.waits[prepared_events.count..]
                .iter()
                .any(|wait| *wait != WaitId::INVALID)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// Existing readiness-only users are a thin input adapter over the joint event engine.
    pub(crate) fn preflight_publish_readiness_batch<const EVENTS: usize>(
        &self,
        events: &[(WaitSourceId, u32, bool)],
    ) -> Result<PreparedReadinessBatch<THREADS, EVENTS>, KernelStatus> {
        let mut output = core::mem::MaybeUninit::uninit();
        unsafe {
            self.preflight_publish_readiness_batch_into(events, output.as_mut_ptr())?;
            Ok(output.assume_init())
        }
    }

    /// Direct-output readiness preflight for callers that keep the complete transaction in
    /// operation-local scratch.  The event iterator is bounded by the caller's const generic;
    /// the resulting proof is initialized in its final slot.
    pub(crate) unsafe fn preflight_publish_readiness_batch_into<const EVENTS: usize>(
        &self,
        events: &[(WaitSourceId, u32, bool)],
        output: *mut PreparedReadinessBatch<THREADS, EVENTS>,
    ) -> Result<(), KernelStatus> {
        self.preflight_wait_event_batch_inner_into(
            events.iter().copied().map(|(source, readiness, terminal)| {
                WaitEvent::PublishReadiness {
                    source,
                    readiness,
                    terminal,
                }
            }),
            &[],
            output,
        )
    }

    fn preflight_wait_event_batch_inner<const EVENTS: usize, I>(
        &self,
        events: I,
        frozen_threads: &[ThreadKey],
    ) -> Result<PreparedWaitEventBatch<THREADS, EVENTS>, KernelStatus>
    where
        I: IntoIterator<Item = WaitEvent>,
        I::IntoIter: ExactSizeIterator,
    {
        let mut output =
            core::mem::MaybeUninit::<PreparedWaitEventBatch<THREADS, EVENTS>>::uninit();
        unsafe {
            self.preflight_wait_event_batch_inner_into(
                events,
                frozen_threads,
                output.as_mut_ptr(),
            )?;
            Ok(output.assume_init())
        }
    }

    unsafe fn preflight_wait_event_batch_inner_into<const EVENTS: usize, I>(
        &self,
        events: I,
        frozen_threads: &[ThreadKey],
        output: *mut PreparedWaitEventBatch<THREADS, EVENTS>,
    ) -> Result<(), KernelStatus>
    where
        I: IntoIterator<Item = WaitEvent>,
        I::IntoIter: ExactSizeIterator,
    {
        let events = events.into_iter();
        let event_count = events.len();
        if event_count > EVENTS || frozen_threads.len() > THREADS {
            return Err(KernelStatus::ResourceExhausted);
        }
        for (index, thread) in frozen_threads.iter().enumerate() {
            if frozen_threads[..index].contains(thread) {
                return Err(KernelStatus::InvalidDescriptor);
            }
        }

        core::ptr::addr_of_mut!((*output).events).write([None; EVENTS]);
        core::ptr::addr_of_mut!((*output).event_count).write(event_count);
        core::ptr::addr_of_mut!((*output).excluded_threads).write([ThreadKey::INVALID; THREADS]);
        core::ptr::addr_of_mut!((*output).excluded_thread_count).write(frozen_threads.len());
        core::ptr::addr_of_mut!((*output).after_prepared_freeze).write(false);
        core::ptr::addr_of_mut!((*output).wakes).write(WakeBatch::new());
        core::ptr::addr_of_mut!((*output).entries).write([None; THREADS]);
        core::ptr::addr_of_mut!((*output).count).write(0);
        let prepared_events = &mut *core::ptr::addr_of_mut!((*output).events);
        let wakes = &mut *core::ptr::addr_of_mut!((*output).wakes);
        let entries = &mut *core::ptr::addr_of_mut!((*output).entries);
        let mut seen_sources = [WaitSourceId::INVALID; EVENTS];
        let mut terminated = [false; THREADS];
        let excluded_threads = &mut *core::ptr::addr_of_mut!((*output).excluded_threads);
        excluded_threads[..frozen_threads.len()].copy_from_slice(frozen_threads);

        for (slot, entry) in self.waits.iter().copied().enumerate() {
            if !matches!(entry.state, WaitState::Registering | WaitState::Waiting)
                || !frozen_threads.contains(&entry.owner)
            {
                continue;
            }
            terminated[slot] = true;
        }

        // An active registration must never be left attached to an Idle/Terminal entry. The
        // only permitted exception is a pending entry covered by this exact freeze projection;
        // its registration is detached by the freeze commit before this event can commit.
        for (registration_index, registration) in self.registrations.iter().enumerate() {
            if !registration.active {
                continue;
            }
            let wait_slot = match self.locate_wait(registration.wait) {
                Ok(slot) => slot,
                Err(_) => return Err(KernelStatus::StalePermit),
            };
            let entry = self.waits[wait_slot];
            if !terminated[wait_slot]
                && !matches!(entry.state, WaitState::Registering | WaitState::Waiting)
            {
                return Err(KernelStatus::StalePermit);
            }
            if registration.spec_index >= entry.spec_count {
                return Err(KernelStatus::StalePermit);
            }
            if entry.specs[registration.spec_index as usize].source != registration.source {
                return Err(KernelStatus::StalePermit);
            }
            if self.registrations[..registration_index]
                .iter()
                .any(|previous| {
                    previous.active
                        && previous.wait == registration.wait
                        && previous.spec_index == registration.spec_index
                })
            {
                return Err(KernelStatus::StalePermit);
            }
        }

        for (index, event) in events.enumerate() {
            let source = event.source();
            if seen_sources[..index].contains(&source) {
                return Err(KernelStatus::InvalidDescriptor);
            }
            seen_sources[index] = source;
            let source_slot = self.locate_source(source)?;
            let before = self.sources[source_slot];
            let (after, publish_snapshot, event_is_idempotent) =
                match event {
                    WaitEvent::PublishReadiness {
                        readiness,
                        terminal,
                        ..
                    } => {
                        if terminal && readiness == 0 {
                            return Err(KernelStatus::InvalidDescriptor);
                        }
                        let SourceSlot::Live {
                            sequence,
                            readiness: before_readiness,
                            ..
                        } = before
                        else {
                            unreachable!()
                        };
                        if terminal && sequence == u64::MAX {
                            if before_readiness != readiness {
                                return Err(KernelStatus::StalePermit);
                            }
                            if self.registrations.iter().any(|registration| {
                                registration.active && registration.source == source
                            }) {
                                return Err(KernelStatus::StalePermit);
                            }
                            (before, Some((u64::MAX, readiness, terminal)), true)
                        } else {
                            let after_sequence = if terminal {
                                u64::MAX
                            } else {
                                next_ordinary_sequence(sequence)?
                            };
                            (
                                SourceSlot::Live {
                                    generation: source.generation,
                                    readiness,
                                    sequence: after_sequence,
                                },
                                Some((after_sequence, readiness, terminal)),
                                false,
                            )
                        }
                    }
                    WaitEvent::ObserveTerminalSnapshot { readiness, .. } => {
                        if readiness == 0 {
                            return Err(KernelStatus::InvalidDescriptor);
                        }
                        let SourceSlot::Live {
                            sequence,
                            readiness: found_readiness,
                            ..
                        } = before
                        else {
                            unreachable!()
                        };
                        if sequence != u64::MAX || found_readiness != readiness {
                            return Err(KernelStatus::StalePermit);
                        }
                        if self.registrations.iter().any(|registration| {
                            registration.active && registration.source == source
                        }) {
                            return Err(KernelStatus::StalePermit);
                        }
                        (before, None, true)
                    }
                    WaitEvent::DestroySource { .. } => (
                        if source.generation == u32::MAX {
                            SourceSlot::Retired
                        } else {
                            SourceSlot::Vacant {
                                next_generation: source.generation + 1,
                            }
                        },
                        None,
                        false,
                    ),
                };

            if !event_is_idempotent {
                for registration in self.registrations.iter() {
                    if !registration.active || registration.source != source {
                        continue;
                    }
                    let wait_slot = self.locate_wait(registration.wait)?;
                    if terminated[wait_slot] {
                        continue;
                    }
                    let entry = self.waits[wait_slot];
                    if !matches!(entry.state, WaitState::Registering | WaitState::Waiting) {
                        return Err(KernelStatus::StalePermit);
                    }
                    if registration.spec_index >= entry.spec_count {
                        return Err(KernelStatus::StalePermit);
                    }
                    let spec = entry.specs[registration.spec_index as usize];
                    let result = match publish_snapshot {
                        Some((sequence, readiness, terminal)) => {
                            if !terminal
                                && readiness & spec.interests == 0
                                && sequence == spec.observed_sequence
                            {
                                continue;
                            }
                            WaitResult::ready(
                                spec,
                                sequence,
                                readiness,
                                registration.spec_index as usize,
                            )
                        }
                        None => WaitResult::error(KernelStatus::ProviderDead),
                    };
                    if entry.state == WaitState::Registering {
                        return Err(KernelStatus::OperationDenied);
                    }
                    entries[wakes.as_slice().len()] = Some(WaitEventPreviewWake {
                        wait: registration.wait,
                        owner: entry.owner,
                        next_generation: entry.next_generation,
                        result,
                    });
                    wakes.push(registration.wait);
                    terminated[wait_slot] = true;
                }
            }
            prepared_events[index] = Some(PreparedWaitEvent {
                event,
                before,
                after,
            });
        }
        let wake_count = wakes.as_slice().len();
        *core::ptr::addr_of_mut!((*output).count) = wake_count;
        Ok(())
    }

    /// Commit one exact event simulation.  Every fallible check belongs to preflight; these
    /// assertions form the fail-stop linearization fence and bind source states, future results,
    /// and the actual WakeBatch to the same preview.
    pub(crate) fn commit_wait_event_batch_in_place<const EVENTS: usize>(
        &mut self,
        prepared: &mut PreparedWaitEventBatch<THREADS, EVENTS>,
    ) {
        assert!(prepared.event_count <= EVENTS);
        assert!(prepared.count <= THREADS);
        assert!(prepared.excluded_thread_count <= THREADS);
        assert!(prepared.events[..prepared.event_count]
            .iter()
            .all(Option::is_some));
        assert!(prepared.entries[..prepared.count]
            .iter()
            .all(Option::is_some));
        assert_eq!(prepared.wakes.as_slice().len(), prepared.count);
        assert_eq!(
            prepared.event_count,
            prepared.events[..prepared.event_count]
                .iter()
                .filter(|event| event.is_some())
                .count()
        );
        assert_eq!(
            prepared.count,
            prepared.entries[..prepared.count]
                .iter()
                .filter(|entry| entry.is_some())
                .count()
        );
        for event in prepared.events[..prepared.event_count]
            .iter()
            .copied()
            .flatten()
        {
            let slot = event.event.source().slot as usize;
            assert!(slot < SOURCES);
            assert_eq!(self.sources[slot], event.before);
        }
        for thread in &prepared.excluded_threads[..prepared.excluded_thread_count] {
            let slot = thread.slot as usize;
            assert!(slot < THREADS);
            let entry = self.waits[slot];
            if entry.owner != *thread {
                assert!(!prepared.after_prepared_freeze);
                continue;
            }
            assert!(matches!(entry.state, WaitState::Idle | WaitState::Terminal));
            assert!(!self
                .registrations
                .iter()
                .any(|registration| registration.active && registration.wait.thread == *thread));
        }
        for wake in prepared.entries() {
            let slot = wake.wait().thread.slot as usize;
            let entry = self.waits[slot];
            assert_eq!(entry.owner, wake.owner());
            assert_eq!(entry.active, wake.wait());
            assert_eq!(entry.next_generation, wake.next_generation());
            assert_eq!(entry.state, WaitState::Waiting);
        }

        for event in prepared.events[..prepared.event_count]
            .iter()
            .copied()
            .flatten()
        {
            let slot = event.event.source().slot as usize;
            match event.event {
                WaitEvent::ObserveTerminalSnapshot { .. } => {
                    assert_eq!(event.after, event.before);
                    assert_eq!(self.sources[slot], event.before);
                }
                WaitEvent::PublishReadiness { .. } | WaitEvent::DestroySource { .. } => {
                    if event.after != event.before {
                        self.sources[slot] = event.after;
                    }
                }
            }
        }
        for wake in prepared.entries() {
            let slot = wake.wait().thread.slot as usize;
            self.waits[slot].state = WaitState::Terminal;
            self.waits[slot].result = wake.result();
            self.detach(wake.wait());
        }
        for event in &mut prepared.events[..prepared.event_count] {
            let _ = event
                .take()
                .expect("prepared event prefix must be consumed");
        }
        for entry in &mut prepared.entries[..prepared.count] {
            let _ = entry.take().expect("prepared wake prefix must be consumed");
        }
    }

    /// Host/legacy value wrapper. Formal terminal continuation consumes the exact event preview
    /// in place and does not materialize a returned WakeBatch on the continuation stack.
    pub(crate) fn commit_wait_event_batch<const EVENTS: usize>(
        &mut self,
        mut prepared: PreparedWaitEventBatch<THREADS, EVENTS>,
    ) -> WakeBatch<THREADS> {
        self.commit_wait_event_batch_in_place(&mut prepared);
        *prepared.wakes()
    }

    /// Existing readiness-only users commit the same move-only event token.
    pub(crate) fn commit_publish_readiness_batch<const EVENTS: usize>(
        &mut self,
        prepared: PreparedReadinessBatch<THREADS, EVENTS>,
    ) -> WakeBatch<THREADS> {
        let mut prepared = prepared;
        self.commit_publish_readiness_batch_in_place(&mut prepared);
        *prepared.wakes()
    }

    /// In-place readiness commit for an outer transaction whose proof is owned by scratch.  The
    /// caller retains the exact WakeBatch projection after this method returns.
    pub(crate) fn commit_publish_readiness_batch_in_place<const EVENTS: usize>(
        &mut self,
        prepared: &mut PreparedReadinessBatch<THREADS, EVENTS>,
    ) {
        self.commit_wait_event_batch_in_place(prepared)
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

    /// Derive a source level while replacing only the bits owned by this producer. The caller
    /// must keep the joint source gate through publication/preflight; the resulting ordinary
    /// event token then binds the complete source snapshot and future wakes. No second sequence
    /// or cached level is introduced. Whole-source terminal/destruction keeps its own semantics.
    pub(crate) fn readiness_after_update(
        &self,
        source: WaitSourceId,
        owned_mask: u32,
        readiness: u32,
    ) -> Result<u32, KernelStatus> {
        if owned_mask == 0 || readiness & !owned_mask != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let (sequence, current) = self.source_snapshot(source)?;
        if sequence == u64::MAX {
            return Err(KernelStatus::ResourceExhausted);
        }
        Ok((current & !owned_mask) | readiness)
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
            } if found_sequence != u64::MAX
                && found_sequence == sequence
                && found_readiness == readiness =>
            {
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
        self.preflight_publish_terminal_readiness(source, readiness)?;
        let mut wakes = WakeBatch::new();
        self.commit_publish_terminal_readiness_in_place(source, readiness, &mut wakes);
        Ok(wakes)
    }

    /// Infallible terminal publish after [`Self::preflight_publish_terminal_readiness`].
    /// Does not copy the registration table; wakes are appended into the caller-owned batch.
    #[inline(never)]
    pub(crate) fn commit_publish_terminal_readiness_in_place(
        &mut self,
        source: WaitSourceId,
        readiness: u32,
        wakes: &mut WakeBatch<THREADS>,
    ) {
        debug_assert_ne!(readiness, 0);
        let source_slot = self
            .locate_source(source)
            .expect("terminal readiness preflight kept the source live");
        match self.sources[source_slot] {
            SourceSlot::Live {
                readiness: found,
                sequence: u64::MAX,
                ..
            } if found == readiness => return,
            SourceSlot::Live {
                sequence: u64::MAX, ..
            } => unreachable!("terminal readiness preflight rejected a mismatched snapshot"),
            SourceSlot::Live { .. } => {}
            SourceSlot::Vacant { .. } | SourceSlot::Retired => unreachable!(),
        }
        self.sources[source_slot] = SourceSlot::Live {
            generation: source.generation,
            readiness,
            sequence: u64::MAX,
        };

        for index in 0..REGISTRATIONS {
            let registration = self.registrations[index];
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
                && !wakes.as_slice().contains(&registration.wait)
            {
                wakes.push(registration.wait);
            }
        }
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

    /// Cancel only the exact single-source wait currently owned by this WaitId. This lets a
    /// typed producer interrupt its provider wait without disturbing a different wait or a
    /// multi-source registration.
    pub(crate) fn cancel_wait_if_waiting_on_source(
        &mut self,
        wait: WaitId,
        source: WaitSourceId,
        interests: u32,
    ) -> Result<bool, KernelStatus> {
        let slot = self.locate_wait(wait)?;
        let entry = &self.waits[slot];
        if entry.state != WaitState::Waiting || entry.spec_count != 1 {
            return Ok(false);
        }
        let spec = entry.specs[0];
        if spec.source != source || spec.interests != interests {
            return Ok(false);
        }
        self.cancel_wait(wait, CancelCause::Cancelled)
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
                    return Err(KernelStatus::ClockEpochMismatch);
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

    /// Effect-free replay observation for an exact source identity retained by its typed owner.
    /// A live source means destruction has not committed. A malformed identity is never accepted
    /// as a tombstone; only the generational stale result for a well-formed identity proves that
    /// the exact old source is no longer live in this slot.
    pub(crate) fn preflight_observe_source_destroyed(
        &self,
        source: WaitSourceId,
    ) -> Result<(), KernelStatus> {
        match self.locate_source(source) {
            Err(KernelStatus::StaleHandle) => Ok(()),
            Ok(_) => Err(KernelStatus::WrongState),
            Err(status) => Err(status),
        }
    }

    /// Unpublished object teardown must not discover or terminate an unrelated waiter.  The
    /// endpoint/object composite therefore proves that its source is live and registration-free
    /// before the final reference release; unlike [`Self::preflight_destroy_source`], this is not
    /// merely a slot/generation check.
    pub(crate) fn preflight_destroy_unregistered_source(
        &self,
        source: WaitSourceId,
    ) -> Result<(), KernelStatus> {
        self.locate_source(source)?;
        if self
            .registrations
            .iter()
            .any(|registration| registration.active && registration.source == source)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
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
        let prepared = self.preflight_take_result(wait)?;
        Ok(self.commit_take_result(prepared))
    }

    /// Read-only first half of terminal-result consumption.  Registering and Waiting are
    /// deliberately reported as WouldBlock; Idle and stale identities retain locate_wait's
    /// StaleHandle rejection.
    pub(crate) fn preflight_take_result(
        &self,
        wait: WaitId,
    ) -> Result<PreparedWaitResult, KernelStatus> {
        let slot = self.locate_wait(wait)?;
        if self.waits[slot].state != WaitState::Terminal {
            return Err(KernelStatus::WouldBlock);
        }
        let entry = self.waits[slot];
        Ok(PreparedWaitResult {
            wait,
            owner: entry.owner,
            next_generation: entry.next_generation,
            result: entry.result,
        })
    }

    /// Assert-only bridge from an event preview to the exact terminal snapshot created by the
    /// event commit. This intentionally has no fallible lookup and no mutation so formal commit
    /// can validate every wake before consuming the first result.
    pub(crate) fn observe_terminal_snapshot(
        &self,
        preview: WaitEventPreviewWake,
    ) -> PreparedWaitResult {
        let slot = preview.wait.thread.slot as usize;
        assert!(slot < THREADS);
        let entry = self.waits[slot];
        assert_eq!(preview.owner, preview.wait.thread);
        assert_eq!(entry.owner, preview.owner);
        assert_eq!(entry.active, preview.wait);
        assert_eq!(entry.next_generation, preview.next_generation);
        assert_eq!(entry.state, WaitState::Terminal);
        assert_eq!(entry.result, preview.result);
        assert!(!self
            .registrations
            .iter()
            .any(|registration| registration.active && registration.wait == preview.wait));
        PreparedWaitResult {
            wait: preview.wait,
            owner: preview.owner,
            next_generation: preview.next_generation,
            result: preview.result,
        }
    }

    /// Assert the exact identity and result of a previously observed terminal snapshot.
    pub(crate) fn assert_prepared_wait_result(&self, prepared: &PreparedWaitResult) {
        let slot = prepared.wait.thread.slot as usize;
        assert!(slot < THREADS);
        let entry = self.waits[slot];
        assert_eq!(prepared.owner, prepared.wait.thread);
        assert_eq!(entry.owner, prepared.owner);
        assert_eq!(entry.active, prepared.wait);
        assert_eq!(entry.next_generation, prepared.next_generation);
        assert_eq!(entry.state, WaitState::Terminal);
        assert_eq!(entry.result, prepared.result);
        assert!(!self
            .registrations
            .iter()
            .any(|registration| registration.active && registration.wait == prepared.wait));
    }

    /// Infallible second half of terminal-result consumption.  The token is move-only and its
    /// exact wait identity binds cleanup to the same entry examined by preflight_take_result.
    pub(crate) fn commit_take_result(&mut self, prepared: PreparedWaitResult) -> WaitResult {
        let slot = prepared.wait.thread.slot as usize;
        let entry = &mut self.waits[slot];
        assert_eq!(entry.active, prepared.wait);
        assert_eq!(entry.state, WaitState::Terminal);
        assert_eq!(entry.owner, prepared.owner);
        assert_eq!(entry.next_generation, prepared.next_generation);
        assert_eq!(entry.result, prepared.result);
        *entry = WaitEntry::fresh();
        entry.owner = prepared.owner;
        entry.next_generation = prepared.next_generation;
        prepared.result
    }

    pub fn registration_count(&self) -> usize {
        self.registrations
            .iter()
            .filter(|registration| registration.active)
            .count()
    }

    /// Read-only proof for a boot handoff that wakes one already-blocked thread.  This is kept
    /// crate-private because ordinary callers must never inspect another thread's registration.
    /// The exact generation, Waiting state, one specification and one registration are all part
    /// of the proof; in particular a second active registration is rejected before any Ready
    /// publication can terminalize the waiter.
    pub(crate) fn preflight_exact_waiting_registration(
        &self,
        wait: WaitId,
        source: WaitSourceId,
        interests: u32,
    ) -> Result<(), KernelStatus> {
        if interests == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let slot = self.locate_wait(wait)?;
        let entry = self.waits[slot];
        if entry.active != wait || entry.state != WaitState::Waiting || entry.spec_count != 1 {
            return Err(KernelStatus::StalePermit);
        }
        let spec = entry.specs[0];
        if spec.source != source || spec.interests != interests {
            return Err(KernelStatus::OperationDenied);
        }
        let registrations = self
            .registrations
            .iter()
            .filter(|registration| registration.active && registration.wait == wait)
            .count();
        if self.registration_count() != 1
            || registrations != 1
            || !self.registrations.iter().any(|registration| {
                registration.active
                    && registration.wait == wait
                    && registration.source == source
                    && registration.spec_index == 0
            })
        {
            return Err(KernelStatus::StalePermit);
        }
        self.locate_source(source).map(|_| ())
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
    extern crate std;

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
    fn zero_spec_waitmany_sleep_uses_only_deadline_and_never_reads_a_buffer() {
        let stamp = RevocationStamp::new(9, 4);
        let (table, objects, mut core, _buffer, _) = formal_fixture(WAIT_RIGHT, stamp, 1, 0);
        let wait = prepared(
            prepare_wait_control(
                &table,
                &objects,
                &mut core,
                thread(0, 1),
                wait_request(RawHandle::INVALID, 0, Deadline::new(40, 7)),
                Deadline::new(10, 7),
            )
            .unwrap(),
        );
        assert_eq!(objects.reads.get(), 0);
        assert_eq!(core.registration_count(), 0);
        assert_eq!(core.next_deadline(), Ok(Some(Deadline::new(40, 7))));
        assert_eq!(
            core.commit_wait(wait, Deadline::new(11, 7)).unwrap(),
            WaitCommit::Waiting
        );
        assert_eq!(core.registration_count(), 0);
        assert_eq!(core.next_deadline(), Ok(Some(Deadline::new(40, 7))));
        assert_eq!(core.expire_due(Deadline::new(40, 7)).as_slice(), &[wait]);
        assert_eq!(
            core.take_result(wait).unwrap().status,
            KernelStatus::DeadlineExceeded
        );
        assert_eq!(core.next_deadline(), Ok(None));
        assert_eq!(
            prepare_wait_control(
                &table,
                &objects,
                &mut core,
                thread(0, 1),
                wait_request(
                    RawHandle::new(99, 1, HandleType::Buffer).unwrap(),
                    0,
                    Deadline::new(50, 7)
                ),
                Deadline::new(12, 7),
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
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
    fn readiness_update_preserves_other_bits_and_exact_event_fences() {
        let mut core = core();
        let source = core.create_source().unwrap();
        core.publish_readiness(source, 2).unwrap();
        assert_eq!(core.readiness_after_update(source, 1, 1), Ok(3));
        assert_eq!(core.readiness_after_update(source, 1, 0), Ok(2));
        assert_eq!(core.readiness_after_update(source, 2, 0), Ok(0));
        assert_eq!(
            core.readiness_after_update(source, 0, 0),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            core.readiness_after_update(source, 1, 2),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(core.source_snapshot(source), Ok((1, 2)));
        // An uninterested waiter still observes a change in the shared source sequence.
        let wait = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[spec(source, 1, 77)],
                Deadline::new(100, 1),
                Deadline::new(1, 1),
            )
            .unwrap(),
        );
        assert_eq!(
            core.commit_wait(wait, Deadline::new(2, 1)),
            Ok(WaitCommit::Waiting)
        );
        let level = core.readiness_after_update(source, 1, 1).unwrap();
        let event = core
            .preflight_publish_readiness_batch::<1>(&[(source, level, false)])
            .unwrap();
        assert_eq!(event.wakes().as_slice(), &[wait]);
        core.publish_readiness(source, 2).unwrap();
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            core.commit_publish_readiness_batch(event);
        }))
        .is_err());
        assert_eq!(core.source_snapshot(source), Ok((2, 2)));
        let result = core.take_result(wait).unwrap();
        assert_eq!(result.readiness_sequence, 2);
        assert_eq!(result.readiness, 2);
        let level = core.readiness_after_update(source, 1, 1).unwrap();
        let event = core
            .preflight_publish_readiness_batch::<1>(&[(source, level, false)])
            .unwrap();
        core.commit_publish_readiness_batch(event);
        assert_eq!(core.source_snapshot(source), Ok((3, 3)));
        assert_eq!(core.readiness_after_update(source, 2, 0), Ok(1));
        core.publish_terminal_readiness(source, 2).unwrap();
        assert_eq!(
            core.readiness_after_update(source, 1, 1),
            Err(KernelStatus::ResourceExhausted)
        );
        core.destroy_source(source).unwrap();
        let replacement = core.create_source().unwrap();
        assert_ne!(source, replacement);
        assert!(core.readiness_after_update(source, 1, 1).is_err());
        assert_eq!(core.source_snapshot(replacement), Ok((0, 0)));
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
    fn ordinary_sequence_exhaustion_preserves_wait_and_terminal_custody() {
        let mut core = core();
        let source = core.create_source().unwrap();
        core.sources[source.slot as usize] = SourceSlot::Live {
            generation: source.generation,
            readiness: 0,
            sequence: u64::MAX - 2,
        };
        core.preflight_publish_readiness(source).unwrap();
        assert!(core
            .publish_readiness(source, 0)
            .unwrap()
            .as_slice()
            .is_empty());
        assert_eq!(core.source_snapshot(source), Ok((u64::MAX - 1, 0)));

        let wait = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[WaitSpec {
                    source,
                    interests: 2,
                    observed_sequence: u64::MAX - 1,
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
        let sources = core.sources;
        let waits = core.waits;
        let registrations = core.registrations;
        assert_eq!(
            core.preflight_publish_readiness(source),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(
            core.publish_readiness(source, 2),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(
            core.publish_readiness_exact(source, u64::MAX, 2),
            Err(KernelStatus::StalePermit)
        );
        assert!(matches!(
            core.preflight_publish_readiness_batch::<1>(&[(source, 2, false)]),
            Err(KernelStatus::ResourceExhausted)
        ));
        assert!(matches!(
            core.preflight_wait_event_batch_after_freeze::<1>(
                &[WaitEvent::PublishReadiness {
                    source,
                    readiness: 2,
                    terminal: false
                }],
                &[thread(1, 2)],
            ),
            Err(KernelStatus::ResourceExhausted)
        ));
        let freeze = core
            .preflight_freeze_threads_exact::<4>(&[thread(1, 2)])
            .unwrap();
        assert!(matches!(
            core.preflight_wait_event_batch_after_prepared_freeze::<1, 4>(
                &[WaitEvent::PublishReadiness {
                    source,
                    readiness: 2,
                    terminal: false
                }],
                &freeze,
            ),
            Err(KernelStatus::ResourceExhausted)
        ));
        assert_eq!(core.sources, sources);
        assert_eq!(core.waits, waits);
        assert_eq!(core.registrations, registrations);

        assert_eq!(
            core.publish_terminal_readiness(source, 2)
                .unwrap()
                .as_slice(),
            &[wait]
        );
        assert_eq!(core.source_snapshot(source), Ok((u64::MAX, 2)));
        assert_eq!(core.registration_count(), 0);
        let sources = core.sources;
        let waits = core.waits;
        let registrations = core.registrations;
        assert_eq!(
            core.consume_readiness_exact(source, u64::MAX, 2),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(core.sources, sources);
        assert_eq!(core.waits, waits);
        assert_eq!(core.registrations, registrations);
        assert!(core
            .publish_terminal_readiness(source, 2)
            .unwrap()
            .as_slice()
            .is_empty());
        assert_eq!(core.take_result(wait).unwrap().readiness_sequence, u64::MAX);
        core.preflight_destroy_terminal_source(source, 2).unwrap();
        assert!(core.destroy_source(source).unwrap().as_slice().is_empty());
        let replacement = core.create_source().unwrap();
        assert_ne!(replacement, source);
        assert_eq!(core.source_snapshot(replacement), Ok((0, 0)));
    }

    #[test]
    fn prepared_freeze_revalidation_rejects_ordinary_terminal_sequence() {
        let mut core = core();
        let source = core.create_source().unwrap();
        core.sources[source.slot as usize] = SourceSlot::Live {
            generation: source.generation,
            readiness: 0,
            sequence: u64::MAX - 2,
        };
        let freeze = core
            .preflight_freeze_threads_exact::<4>(&[thread(0, 1)])
            .unwrap();
        let preview = core
            .preflight_wait_event_batch_after_prepared_freeze::<1, 4>(
                &[WaitEvent::PublishReadiness {
                    source,
                    readiness: 1,
                    terminal: false,
                }],
                &freeze,
            )
            .unwrap();
        core.sources[source.slot as usize] = SourceSlot::Live {
            generation: source.generation,
            readiness: 0,
            sequence: u64::MAX - 1,
        };
        let sources = core.sources;
        let waits = core.waits;
        let registrations = core.registrations;
        assert_eq!(
            core.revalidate_wait_event_batch_after_prepared_freeze(&preview, &freeze),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(core.sources, sources);
        assert_eq!(core.waits, waits);
        assert_eq!(core.registrations, registrations);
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
    fn terminal_readiness_preview_replays_exact_and_rejects_different_level() {
        let mut core = core();
        let source = core.create_source().unwrap();
        assert!(core
            .publish_terminal_readiness(source, 3)
            .unwrap()
            .as_slice()
            .is_empty());
        let preview = core
            .preflight_publish_readiness_batch::<2>(&[(source, 3, true)])
            .unwrap();
        assert!(preview.wakes().as_slice().is_empty());
        assert!(preview.entries().next().is_none());
        let sources_before = core.sources;
        let waits_before = core.waits;
        let registrations_before = core.registrations;
        let actual = core.commit_publish_readiness_batch(preview);
        assert!(actual.as_slice().is_empty());
        assert_eq!(core.sources, sources_before);
        assert_eq!(core.waits, waits_before);
        assert_eq!(core.registrations, registrations_before);
        assert_eq!(core.source_snapshot(source), Ok((u64::MAX, 3)));
        assert!(matches!(
            core.preflight_publish_readiness_batch::<2>(&[(source, 4, true)]),
            Err(KernelStatus::StalePermit)
        ));
        assert_eq!(core.source_snapshot(source), Ok((u64::MAX, 3)));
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
    fn readiness_preview_binds_future_result_and_rejects_registering_race() {
        let mut core = core();
        let source = core.create_source().unwrap();
        let wait = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[spec(source, 0, 0x42)],
                Deadline::new(50, 3),
                Deadline::new(10, 3),
            )
            .unwrap(),
        );
        assert_eq!(
            core.commit_wait(wait, Deadline::new(11, 3)).unwrap(),
            WaitCommit::Waiting
        );
        let preview = core
            .preflight_publish_readiness_batch::<2>(&[(source, 1, false)])
            .unwrap();
        assert_eq!(preview.wakes().as_slice(), &[wait]);
        let wake = preview.entries().next().unwrap();
        assert_eq!(wake.wait(), wait);
        assert_eq!(wake.owner(), wait.thread);
        assert_eq!(wake.result().user_key, 0x42);
        let actual = core.commit_publish_readiness_batch(preview);
        assert_eq!(actual.as_slice(), &[wait]);
        assert_eq!(core.take_result(wait).unwrap().user_key, 0x42);

        let source = core.create_source().unwrap();
        let registering = prepared(
            core.prepare_wait(
                thread(1, 2),
                &[spec(source, 0, 0)],
                Deadline::new(50, 3),
                Deadline::new(10, 3),
            )
            .unwrap(),
        );
        assert!(matches!(
            core.preflight_publish_readiness_batch::<2>(&[(source, 1, false)]),
            Err(KernelStatus::OperationDenied)
        ));
        assert!(core
            .publish_readiness(source, 1)
            .unwrap()
            .as_slice()
            .is_empty());
        assert_eq!(
            core.commit_wait(registering, Deadline::new(11, 3)).unwrap(),
            WaitCommit::Immediate(WaitResult::ready(spec(source, 0, 0), 1, 1, 0))
        );
    }

    #[test]
    fn readiness_preview_applies_multi_source_wait_in_event_order() {
        let mut core = core();
        let first = core.create_source().unwrap();
        let second = core.create_source().unwrap();
        let wait = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[spec(first, 0, 0x11), spec(second, 0, 0x22)],
                Deadline::new(50, 3),
                Deadline::new(10, 3),
            )
            .unwrap(),
        );
        assert_eq!(
            core.commit_wait(wait, Deadline::new(11, 3)).unwrap(),
            WaitCommit::Waiting
        );
        let preview = core
            .preflight_publish_readiness_batch::<2>(&[(first, 1, false), (second, 2, false)])
            .unwrap();
        let wake = preview.entries().next().unwrap();
        assert_eq!(wake.wait(), wait);
        assert_eq!(wake.result().spec_index, 0);
        assert_eq!(wake.result().user_key, 0x11);
        let actual = core.commit_publish_readiness_batch(preview);
        assert_eq!(actual.as_slice(), &[wait]);
        assert_eq!(core.take_result(wait).unwrap().spec_index, 0);
    }

    #[test]
    fn mixed_wait_events_resolve_one_wait_by_the_first_event() {
        let mut publish_first = core();
        let first = publish_first.create_source().unwrap();
        let second = publish_first.create_source().unwrap();
        let wait = prepared(
            publish_first
                .prepare_wait(
                    thread(0, 1),
                    &[spec(first, 0, 0x11), spec(second, 0, 0x22)],
                    Deadline::new(50, 3),
                    Deadline::new(10, 3),
                )
                .unwrap(),
        );
        assert_eq!(
            publish_first
                .commit_wait(wait, Deadline::new(11, 3))
                .unwrap(),
            WaitCommit::Waiting
        );
        let preview = publish_first
            .preflight_wait_event_batch::<2>(&[
                WaitEvent::PublishReadiness {
                    source: first,
                    readiness: 7,
                    terminal: true,
                },
                WaitEvent::DestroySource { source: second },
            ])
            .unwrap();
        assert_eq!(preview.wakes().as_slice(), &[wait]);
        let future = preview.entries().next().unwrap().result();
        assert_eq!(future.status, KernelStatus::Success);
        assert_eq!(future.user_key, 0x11);
        assert_eq!(future.spec_index, 0);
        assert_eq!(
            publish_first.commit_wait_event_batch(preview).as_slice(),
            &[wait]
        );
        assert_eq!(publish_first.take_result(wait).unwrap(), future);

        let mut destroy_first = core();
        let first = destroy_first.create_source().unwrap();
        let second = destroy_first.create_source().unwrap();
        let wait = prepared(
            destroy_first
                .prepare_wait(
                    thread(0, 1),
                    &[spec(first, 0, 0x11), spec(second, 0, 0x22)],
                    Deadline::new(50, 3),
                    Deadline::new(10, 3),
                )
                .unwrap(),
        );
        assert_eq!(
            destroy_first
                .commit_wait(wait, Deadline::new(11, 3))
                .unwrap(),
            WaitCommit::Waiting
        );
        let preview = destroy_first
            .preflight_wait_event_batch::<2>(&[
                WaitEvent::DestroySource { source: second },
                WaitEvent::PublishReadiness {
                    source: first,
                    readiness: 7,
                    terminal: true,
                },
            ])
            .unwrap();
        assert_eq!(preview.wakes().as_slice(), &[wait]);
        let future = preview.entries().next().unwrap().result();
        assert_eq!(future, WaitResult::error(KernelStatus::ProviderDead));
        assert_eq!(
            destroy_first.commit_wait_event_batch(preview).as_slice(),
            &[wait]
        );
        assert_eq!(destroy_first.take_result(wait).unwrap(), future);
    }

    #[test]
    fn mixed_wait_events_wake_two_distinct_waiters_as_one_batch() {
        let mut core = core();
        let ready_source = core.create_source().unwrap();
        let dead_source = core.create_source().unwrap();
        let ready_wait = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[spec(ready_source, 0, 0x31)],
                Deadline::new(50, 3),
                Deadline::new(10, 3),
            )
            .unwrap(),
        );
        let dead_wait = prepared(
            core.prepare_wait(
                thread(1, 2),
                &[spec(dead_source, 0, 0x32)],
                Deadline::new(50, 3),
                Deadline::new(10, 3),
            )
            .unwrap(),
        );
        for wait in [ready_wait, dead_wait] {
            assert_eq!(
                core.commit_wait(wait, Deadline::new(11, 3)).unwrap(),
                WaitCommit::Waiting
            );
        }

        let preview = core
            .preflight_wait_event_batch::<2>(&[
                WaitEvent::PublishReadiness {
                    source: ready_source,
                    readiness: 1,
                    terminal: true,
                },
                WaitEvent::DestroySource {
                    source: dead_source,
                },
            ])
            .unwrap();
        assert_eq!(preview.wakes().as_slice(), &[ready_wait, dead_wait]);
        assert_eq!(
            core.commit_wait_event_batch(preview).as_slice(),
            &[ready_wait, dead_wait]
        );
        assert_eq!(
            core.take_result(ready_wait).unwrap().status,
            KernelStatus::Success
        );
        assert_eq!(
            core.take_result(dead_wait).unwrap().status,
            KernelStatus::ProviderDead
        );
    }

    #[test]
    fn after_freeze_preview_excludes_only_the_exact_thread_generation() {
        let mut exact_generation = core();
        let source = exact_generation.create_source().unwrap();
        let frozen_wait = prepared(
            exact_generation
                .prepare_wait(
                    thread(0, 1),
                    &[spec(source, 0, 0x41)],
                    Deadline::new(50, 3),
                    Deadline::new(10, 3),
                )
                .unwrap(),
        );
        let live_wait = prepared(
            exact_generation
                .prepare_wait(
                    thread(1, 2),
                    &[spec(source, 0, 0x42)],
                    Deadline::new(50, 3),
                    Deadline::new(10, 3),
                )
                .unwrap(),
        );
        for wait in [frozen_wait, live_wait] {
            assert_eq!(
                exact_generation
                    .commit_wait(wait, Deadline::new(11, 3))
                    .unwrap(),
                WaitCommit::Waiting
            );
        }
        let preview = exact_generation
            .preflight_wait_event_batch_after_freeze::<1>(
                &[WaitEvent::PublishReadiness {
                    source,
                    readiness: 1,
                    terminal: true,
                }],
                &[thread(0, 1)],
            )
            .unwrap();
        assert_eq!(preview.wakes().as_slice(), &[live_wait]);
        assert_eq!(exact_generation.freeze_thread(thread(0, 1)), Ok(()));
        assert_eq!(
            exact_generation.commit_wait_event_batch(preview).as_slice(),
            &[live_wait]
        );
        assert_eq!(
            exact_generation.take_result(frozen_wait).unwrap().status,
            KernelStatus::ProcessExiting
        );
        assert_eq!(
            exact_generation.take_result(live_wait).unwrap().status,
            KernelStatus::Success
        );

        let mut wrong_generation = core();
        let source = wrong_generation.create_source().unwrap();
        let wait = prepared(
            wrong_generation
                .prepare_wait(
                    thread(0, 1),
                    &[spec(source, 0, 0x43)],
                    Deadline::new(50, 3),
                    Deadline::new(10, 3),
                )
                .unwrap(),
        );
        assert_eq!(
            wrong_generation
                .commit_wait(wait, Deadline::new(11, 3))
                .unwrap(),
            WaitCommit::Waiting
        );
        let preview = wrong_generation
            .preflight_wait_event_batch_after_freeze::<1>(
                &[WaitEvent::DestroySource { source }],
                &[thread(0, 2)],
            )
            .unwrap();
        assert_eq!(preview.wakes().as_slice(), &[wait]);
        assert_eq!(
            wrong_generation.commit_wait_event_batch(preview).as_slice(),
            &[wait]
        );
        assert_eq!(
            wrong_generation.take_result(wait).unwrap().status,
            KernelStatus::ProviderDead
        );

        let mut registering_generation = core();
        let source = registering_generation.create_source().unwrap();
        let registering_wait = prepared(
            registering_generation
                .prepare_wait(
                    thread(0, 1),
                    &[spec(source, 0, 0x44)],
                    Deadline::new(50, 3),
                    Deadline::new(10, 3),
                )
                .unwrap(),
        );
        let preview = registering_generation
            .preflight_wait_event_batch_after_freeze::<1>(
                &[WaitEvent::DestroySource { source }],
                &[thread(0, 1)],
            )
            .unwrap();
        assert!(preview.wakes().as_slice().is_empty());
        assert_eq!(registering_generation.freeze_thread(thread(0, 1)), Ok(()));
        assert!(registering_generation
            .commit_wait_event_batch(preview)
            .as_slice()
            .is_empty());
        assert_eq!(
            registering_generation
                .take_result(registering_wait)
                .unwrap()
                .status,
            KernelStatus::ProcessExiting
        );
    }

    #[test]
    fn wait_event_batch_rejects_registering_without_any_source_effect() {
        let mut core = core();
        let ready_source = core.create_source().unwrap();
        let dead_source = core.create_source().unwrap();
        let registering = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[spec(dead_source, 0, 0x51)],
                Deadline::new(50, 3),
                Deadline::new(10, 3),
            )
            .unwrap(),
        );
        let ready_before = core.source_snapshot(ready_source).unwrap();
        let dead_before = core.source_snapshot(dead_source).unwrap();
        assert!(matches!(
            core.preflight_wait_event_batch::<2>(&[
                WaitEvent::PublishReadiness {
                    source: ready_source,
                    readiness: 1,
                    terminal: true,
                },
                WaitEvent::DestroySource {
                    source: dead_source,
                },
            ]),
            Err(KernelStatus::OperationDenied)
        ));
        assert_eq!(core.source_snapshot(ready_source), Ok(ready_before));
        assert_eq!(core.source_snapshot(dead_source), Ok(dead_before));
        assert_eq!(core.registration_count(), 1);
        assert_eq!(
            core.commit_wait(registering, Deadline::new(11, 3)),
            Ok(WaitCommit::Waiting)
        );
    }

    #[test]
    fn wait_event_batch_validation_and_destroy_preserve_source_aba() {
        let mut core = core();
        let source = core.create_source().unwrap();
        assert!(matches!(
            core.preflight_wait_event_batch::<1>(&[
                WaitEvent::DestroySource { source },
                WaitEvent::DestroySource { source },
            ]),
            Err(KernelStatus::ResourceExhausted)
        ));
        assert!(matches!(
            core.preflight_wait_event_batch::<2>(&[
                WaitEvent::DestroySource { source },
                WaitEvent::DestroySource { source },
            ]),
            Err(KernelStatus::InvalidDescriptor)
        ));
        assert!(matches!(
            core.preflight_wait_event_batch::<1>(&[WaitEvent::PublishReadiness {
                source,
                readiness: 0,
                terminal: true,
            }]),
            Err(KernelStatus::InvalidDescriptor)
        ));
        let destroy = core
            .preflight_wait_event_batch::<1>(&[WaitEvent::DestroySource { source }])
            .unwrap();
        assert!(core.commit_wait_event_batch(destroy).as_slice().is_empty());
        assert_eq!(core.source_snapshot(source), Err(KernelStatus::StaleHandle));
        assert!(matches!(
            core.preflight_wait_event_batch::<1>(&[WaitEvent::DestroySource { source }]),
            Err(KernelStatus::StaleHandle)
        ));
        let replacement = core.create_source().unwrap();
        assert_eq!(replacement.slot, source.slot);
        assert_eq!(replacement.generation, source.generation + 1);

        assert!(core
            .publish_terminal_readiness(replacement, 1)
            .unwrap()
            .as_slice()
            .is_empty());
        assert!(matches!(
            core.preflight_wait_event_batch::<1>(&[WaitEvent::PublishReadiness {
                source: replacement,
                readiness: 1,
                terminal: false,
            }]),
            Err(KernelStatus::ResourceExhausted)
        ));

        let mut retiring: WaitCore<1, 1, 1> = WaitCore::new();
        let initial = retiring.create_source().unwrap();
        let terminal_generation = WaitSourceId {
            slot: initial.slot,
            generation: u32::MAX,
        };
        retiring.sources[initial.slot as usize] = SourceSlot::Live {
            generation: u32::MAX,
            readiness: 0,
            sequence: 0,
        };
        let destroy = retiring
            .preflight_wait_event_batch::<1>(&[WaitEvent::DestroySource {
                source: terminal_generation,
            }])
            .unwrap();
        assert!(retiring
            .commit_wait_event_batch(destroy)
            .as_slice()
            .is_empty());
        assert_eq!(
            retiring.source_snapshot(terminal_generation),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            retiring.create_source(),
            Err(KernelStatus::ResourceExhausted)
        );
    }

    #[test]
    fn observe_terminal_snapshot_event_is_exact_noop() {
        let mut core = core();
        let source = core.create_source().unwrap();
        assert!(core
            .publish_terminal_readiness(source, 7)
            .unwrap()
            .as_slice()
            .is_empty());
        let before = core.source_snapshot(source).unwrap();
        let preview = core
            .preflight_wait_event_batch::<1>(&[WaitEvent::ObserveTerminalSnapshot {
                source,
                readiness: 7,
            }])
            .unwrap();
        assert!(preview.wakes().as_slice().is_empty());
        let sources_before = core.sources;
        let waits_before = core.waits;
        let registrations_before = core.registrations;
        assert!(core.commit_wait_event_batch(preview).as_slice().is_empty());
        assert_eq!(core.sources, sources_before);
        assert_eq!(core.waits, waits_before);
        assert_eq!(core.registrations, registrations_before);
        assert_eq!(core.source_snapshot(source), Ok(before));
    }

    #[test]
    fn observe_terminal_snapshot_rejects_nonterminal_and_level_drift() {
        let mut core = core();
        let source = core.create_source().unwrap();
        let before = core.source_snapshot(source).unwrap();
        assert!(matches!(
            core.preflight_wait_event_batch::<1>(&[WaitEvent::ObserveTerminalSnapshot {
                source,
                readiness: 1,
            }]),
            Err(KernelStatus::StalePermit)
        ));
        assert_eq!(core.source_snapshot(source), Ok(before));

        core.publish_terminal_readiness(source, 7).unwrap();
        let before = core.source_snapshot(source).unwrap();
        assert!(matches!(
            core.preflight_wait_event_batch::<1>(&[WaitEvent::ObserveTerminalSnapshot {
                source,
                readiness: 8,
            }]),
            Err(KernelStatus::StalePermit)
        ));
        assert_eq!(core.source_snapshot(source), Ok(before));
    }

    #[test]
    fn observe_terminal_snapshot_rejects_active_registration_without_mutation() {
        let mut core = core();
        let source = core.create_source().unwrap();
        let waiting = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[spec(source, 0, 0x71)],
                Deadline::new(50, 3),
                Deadline::new(10, 3),
            )
            .unwrap(),
        );
        assert_eq!(
            core.commit_wait(waiting, Deadline::new(11, 3)).unwrap(),
            WaitCommit::Waiting
        );
        core.sources[source.slot as usize] = SourceSlot::Live {
            generation: source.generation,
            readiness: 7,
            sequence: u64::MAX,
        };
        let before = core.source_snapshot(source).unwrap();
        assert!(matches!(
            core.preflight_wait_event_batch::<1>(&[WaitEvent::ObserveTerminalSnapshot {
                source,
                readiness: 7,
            }]),
            Err(KernelStatus::StalePermit)
        ));
        assert_eq!(core.source_snapshot(source), Ok(before));
        assert_eq!(core.registration_count(), 1);
    }

    #[test]
    fn wait_event_rejects_registration_with_mismatched_spec_source() {
        let mut core = core();
        let source = core.create_source().unwrap();
        let other = core.create_source().unwrap();
        let waiting = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[spec(source, 0, 0x74)],
                Deadline::new(50, 3),
                Deadline::new(10, 3),
            )
            .unwrap(),
        );
        assert_eq!(
            core.commit_wait(waiting, Deadline::new(11, 3)).unwrap(),
            WaitCommit::Waiting
        );
        core.registrations[0].source = other;
        let source_before = core.source_snapshot(source).unwrap();
        let other_before = core.source_snapshot(other).unwrap();
        assert!(matches!(
            core.preflight_wait_event_batch::<1>(&[WaitEvent::PublishReadiness {
                source,
                readiness: 1,
                terminal: true,
            }]),
            Err(KernelStatus::StalePermit)
        ));
        assert_eq!(core.source_snapshot(source), Ok(source_before));
        assert_eq!(core.source_snapshot(other), Ok(other_before));
        assert_eq!(core.registration_count(), 1);
    }

    #[test]
    fn terminal_readiness_idempotent_retry_rejects_active_registration() {
        let mut core = core();
        let source = core.create_source().unwrap();
        let waiting = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[spec(source, 0, 0x75)],
                Deadline::new(50, 3),
                Deadline::new(10, 3),
            )
            .unwrap(),
        );
        assert_eq!(
            core.commit_wait(waiting, Deadline::new(11, 3)).unwrap(),
            WaitCommit::Waiting
        );
        core.sources[source.slot as usize] = SourceSlot::Live {
            generation: source.generation,
            readiness: 1,
            sequence: u64::MAX,
        };
        let before = core.source_snapshot(source).unwrap();
        assert!(matches!(
            core.preflight_wait_event_batch::<1>(&[WaitEvent::PublishReadiness {
                source,
                readiness: 1,
                terminal: true,
            }]),
            Err(KernelStatus::StalePermit)
        ));
        assert_eq!(core.source_snapshot(source), Ok(before));
        assert_eq!(core.registration_count(), 1);
    }

    #[test]
    fn prepared_freeze_event_fresh_and_replay_use_exact_mechanical_commit() {
        let mut core = core();
        let source = core.create_source().unwrap();
        let waiting = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[spec(source, 0, 0x72)],
                Deadline::new(50, 3),
                Deadline::new(10, 3),
            )
            .unwrap(),
        );
        assert_eq!(
            core.commit_wait(waiting, Deadline::new(11, 3)).unwrap(),
            WaitCommit::Waiting
        );
        let fresh = core
            .preflight_freeze_threads_exact::<4>(&[thread(0, 1)])
            .unwrap();
        let preview = core
            .preflight_wait_event_batch_after_prepared_freeze::<1, 4>(
                &[WaitEvent::PublishReadiness {
                    source,
                    readiness: 1,
                    terminal: true,
                }],
                &fresh,
            )
            .unwrap();
        assert_eq!(
            core.revalidate_wait_event_batch_after_prepared_freeze(&preview, &fresh),
            Ok(())
        );
        core.commit_prepared_freeze_batch(fresh);
        assert!(core.commit_wait_event_batch(preview).as_slice().is_empty());
        assert_eq!(
            core.take_result(waiting).unwrap().status,
            KernelStatus::ProcessExiting
        );

        let replay = core
            .observe_frozen_threads_exact::<4>(&[thread(0, 1)])
            .unwrap();
        let replay_preview = core
            .preflight_wait_event_batch_after_prepared_freeze::<1, 4>(
                &[WaitEvent::ObserveTerminalSnapshot {
                    source,
                    readiness: 1,
                }],
                &replay,
            )
            .unwrap();
        assert!(core
            .commit_wait_event_batch(replay_preview)
            .as_slice()
            .is_empty());
        assert_eq!(core.take_result(waiting), Err(KernelStatus::StaleHandle));
    }

    #[test]
    fn prepared_freeze_event_requires_freeze_commit_before_source_mutation() {
        let mut core = core();
        let source = core.create_source().unwrap();
        let waiting = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[spec(source, 0, 0x73)],
                Deadline::new(50, 3),
                Deadline::new(10, 3),
            )
            .unwrap(),
        );
        assert_eq!(
            core.commit_wait(waiting, Deadline::new(11, 3)).unwrap(),
            WaitCommit::Waiting
        );
        let fresh = core
            .preflight_freeze_threads_exact::<4>(&[thread(0, 1)])
            .unwrap();
        let preview = core
            .preflight_wait_event_batch_after_prepared_freeze::<1, 4>(
                &[WaitEvent::PublishReadiness {
                    source,
                    readiness: 1,
                    terminal: true,
                }],
                &fresh,
            )
            .unwrap();
        let before = core.source_snapshot(source).unwrap();
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            core.commit_wait_event_batch(preview);
        }));
        assert!(panicked.is_err());
        assert_eq!(core.source_snapshot(source), Ok(before));
        assert_eq!(core.registration_count(), 1);
    }

    #[test]
    fn prepared_freeze_event_rejects_same_slot_different_thread_generation() {
        let mut core = core();
        let source = core.create_source().unwrap();
        let freeze = core
            .preflight_freeze_threads_exact::<4>(&[thread(0, 1)])
            .unwrap();
        let preview = core
            .preflight_wait_event_batch_after_prepared_freeze::<1, 4>(
                &[WaitEvent::PublishReadiness {
                    source,
                    readiness: 1,
                    terminal: true,
                }],
                &freeze,
            )
            .unwrap();
        core.commit_prepared_freeze_batch(freeze);
        core.waits[0].owner = thread(0, 2);
        let before = core.source_snapshot(source).unwrap();

        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            core.commit_wait_event_batch(preview);
        }));
        assert!(panicked.is_err());
        assert_eq!(core.source_snapshot(source), Ok(before));
        assert_eq!(core.waits[0].owner, thread(0, 2));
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
    fn source_cancel_only_interrupts_the_exact_single_source_wait() {
        let mut core = core();
        let target_source = core.create_source().unwrap();
        let other_source = core.create_source().unwrap();
        let multi_first = core.create_source().unwrap();
        let multi_second = core.create_source().unwrap();
        let deadline = Deadline::new(50, 3);
        let now = Deadline::new(10, 3);

        let target_wait = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[spec(target_source, 0, 10)],
                deadline,
                now,
            )
            .unwrap(),
        );
        let other_wait = prepared(
            core.prepare_wait(
                thread(1, 2),
                &[spec(other_source, 0, 20)],
                deadline,
                now,
            )
            .unwrap(),
        );
        let multi_wait = prepared(
            core.prepare_wait(
                thread(2, 4),
                &[spec(multi_first, 0, 30), spec(multi_second, 0, 31)],
                deadline,
                now,
            )
            .unwrap(),
        );
        for wait in [target_wait, other_wait, multi_wait] {
            assert_eq!(core.commit_wait(wait, now).unwrap(), WaitCommit::Waiting);
        }
        assert_eq!(core.registration_count(), 4);

        assert_eq!(
            core.cancel_wait_if_waiting_on_source(target_wait, other_source, 1),
            Ok(false)
        );
        assert_eq!(
            core.cancel_wait_if_waiting_on_source(target_wait, target_source, 2),
            Ok(false)
        );
        assert_eq!(core.registration_count(), 4);
        assert_eq!(core.waits[0].state, WaitState::Waiting);
        assert_eq!(core.waits[1].state, WaitState::Waiting);

        assert_eq!(
            core.cancel_wait_if_waiting_on_source(target_wait, target_source, 1),
            Ok(true)
        );
        assert_eq!(core.registration_count(), 3);
        assert_eq!(
            core.cancel_wait_if_waiting_on_source(target_wait, target_source, 1),
            Ok(false)
        );
        assert_eq!(
            core.take_result(target_wait),
            Ok(WaitResult::error(KernelStatus::Cancelled))
        );
        assert_eq!(
            core.cancel_wait_if_waiting_on_source(target_wait, target_source, 1),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            core.cancel_wait_if_waiting_on_source(other_wait, target_source, 1),
            Ok(false)
        );
        assert_eq!(
            core.cancel_wait_if_waiting_on_source(multi_wait, multi_first, 1),
            Ok(false)
        );
        assert_eq!(core.waits[1].state, WaitState::Waiting);
        assert_eq!(core.waits[2].state, WaitState::Waiting);
        assert_eq!(core.registration_count(), 3);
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
    fn prepared_source_has_no_effect_until_commit_and_preserves_generation() {
        let mut core = WaitCore::<1, 1, 1>::new();
        let original = core.create_source().unwrap();
        core.destroy_source(original).unwrap();
        let discarded = core.preflight_create_source().unwrap();
        assert_eq!(discarded.source.slot, original.slot);
        assert_eq!(discarded.source.generation, original.generation + 1);
        let next = core.commit_create_source(core.preflight_create_source().unwrap());
        assert_eq!(next, discarded.source);
        assert_eq!(core.source_snapshot(next), Ok((0, 0)));
        assert!(matches!(
            core.preflight_create_source(),
            Err(KernelStatus::ResourceExhausted)
        ));
    }

    #[test]
    fn insufficient_pair_capacity_preserves_existing_source_generation_and_state() {
        let mut core = WaitCore::<1, 1, 1>::new();
        let existing = core.create_source().unwrap();
        core.publish_readiness(existing, 3).unwrap();
        let sources_before = core.sources;
        let snapshot_before = core.source_snapshot(existing);

        assert!(matches!(
            core.preflight_create_source_pair(),
            Err(KernelStatus::ResourceExhausted)
        ));
        assert_eq!(core.sources, sources_before);
        assert_eq!(core.source_snapshot(existing), snapshot_before);
    }

    #[test]
    #[should_panic]
    fn prepared_source_rejects_vacant_slot_aba() {
        let mut core = WaitCore::<1, 1, 1>::new();
        let stale = core.preflight_create_source().unwrap();
        let source = core.create_source().unwrap();
        core.destroy_source(source).unwrap();
        core.commit_create_source(stale);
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
    fn destroyed_source_observation_rejects_live_and_malformed_but_survives_slot_reuse() {
        let mut core = core();
        let source = core.create_source().unwrap();
        let source_before = core.source_snapshot(source).unwrap();

        assert_eq!(
            core.preflight_observe_source_destroyed(source),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(core.source_snapshot(source), Ok(source_before));
        assert_eq!(
            core.preflight_observe_source_destroyed(WaitSourceId {
                slot: source.slot,
                generation: 0,
            }),
            Err(KernelStatus::InvalidHandle)
        );
        assert_eq!(
            core.preflight_observe_source_destroyed(WaitSourceId {
                slot: u32::MAX,
                generation: source.generation,
            }),
            Err(KernelStatus::InvalidHandle)
        );

        assert!(core.destroy_source(source).unwrap().as_slice().is_empty());
        assert_eq!(core.preflight_observe_source_destroyed(source), Ok(()));

        let replacement = core.create_source().unwrap();
        assert_eq!(replacement.slot, source.slot);
        assert_eq!(replacement.generation, source.generation + 1);
        let replacement_before = core.source_snapshot(replacement).unwrap();
        assert_eq!(core.preflight_observe_source_destroyed(source), Ok(()));
        assert_eq!(core.source_snapshot(replacement), Ok(replacement_before));
        assert_eq!(
            core.preflight_observe_source_destroyed(replacement),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(core.source_snapshot(replacement), Ok(replacement_before));
    }

    #[test]
    fn unpublished_source_destroy_preflight_rejects_an_active_registration_without_mutation() {
        let mut core = core();
        let source = core.create_source().unwrap();
        let snapshot_before = core.source_snapshot(source).unwrap();
        let wait = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[spec(source, 0, 77)],
                Deadline::new(100, 5),
                Deadline::new(1, 5),
            )
            .unwrap(),
        );

        assert_eq!(core.registration_count(), 1);
        assert_eq!(
            core.preflight_destroy_unregistered_source(source),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(core.source_snapshot(source), Ok(snapshot_before));
        assert_eq!(core.registration_count(), 1);

        assert_eq!(core.cancel_wait(wait, CancelCause::Cancelled), Ok(false));
        assert_eq!(core.registration_count(), 0);
        core.preflight_destroy_unregistered_source(source).unwrap();
        assert!(core.destroy_source(source).unwrap().as_slice().is_empty());
        assert_eq!(core.source_snapshot(source), Err(KernelStatus::StaleHandle));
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

    #[test]
    fn terminal_result_preflight_then_commit_consumes_exact_entry() {
        let mut core = core();
        let source = core.create_source().unwrap();
        let wait = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[spec(source, 0, 0x55)],
                Deadline::new(100, 9),
                Deadline::new(1, 9),
            )
            .unwrap(),
        );
        core.commit_wait(wait, Deadline::new(2, 9)).unwrap();
        let wakes = core.publish_readiness(source, 1).unwrap();
        assert_eq!(wakes.as_slice(), &[wait]);
        let prepared = core.preflight_take_result(wait).unwrap();
        assert_eq!(core.registration_count(), 0);
        let result = core.commit_take_result(prepared);
        assert_eq!(result.user_key, 0x55);
        assert!(matches!(
            core.preflight_take_result(wait),
            Err(KernelStatus::StaleHandle)
        ));
    }

    #[test]
    fn terminal_result_preflight_rejects_pending_and_idle_without_mutation() {
        let mut core = core();
        let source = core.create_source().unwrap();
        let wait = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[spec(source, 0, 1)],
                Deadline::new(100, 9),
                Deadline::new(1, 9),
            )
            .unwrap(),
        );
        assert!(matches!(
            core.preflight_take_result(wait),
            Err(KernelStatus::WouldBlock)
        ));
        core.commit_wait(wait, Deadline::new(2, 9)).unwrap();
        assert!(matches!(
            core.preflight_take_result(wait),
            Err(KernelStatus::WouldBlock)
        ));
        core.cancel_wait(wait, CancelCause::Cancelled).unwrap();
        let _ = core.take_result(wait).unwrap();
        assert!(matches!(
            core.preflight_take_result(wait),
            Err(KernelStatus::StaleHandle)
        ));
    }

    #[test]
    fn exact_d90_wait_batch_freezes_pending_and_preserves_idle() {
        let mut core = core();
        let source = core.create_source().unwrap();
        let waiting = prepared(
            core.prepare_wait(
                thread(1, 2),
                &[spec(source, 0, 0x90)],
                Deadline::new(100, 9),
                Deadline::new(1, 9),
            )
            .unwrap(),
        );
        assert_eq!(
            core.commit_wait(waiting, Deadline::new(2, 9)),
            Ok(WaitCommit::Waiting)
        );
        let batch = core
            .preflight_freeze_threads_exact::<4>(&[thread(0, 1), thread(1, 2)])
            .unwrap();
        assert_eq!(core.revalidate_prepared_freeze_batch(&batch), Ok(()));
        core.commit_prepared_freeze_batch(batch);
        assert_eq!(core.registration_count(), 0);
        assert_eq!(
            core.preflight_take_result(waiting).unwrap().result.status,
            KernelStatus::ProcessExiting
        );
        assert_eq!(core.preflight_unbind_thread(thread(0, 1)), Ok(()));
    }

    #[test]
    fn exact_d90_wait_batch_rejects_duplicate_stale_and_pending_replay_without_mutation() {
        let mut core = core();
        let source = core.create_source().unwrap();
        let wait = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[spec(source, 0, 0x91)],
                Deadline::new(100, 9),
                Deadline::new(1, 9),
            )
            .unwrap(),
        );
        assert!(matches!(
            core.preflight_freeze_threads_exact::<4>(&[thread(0, 1), thread(0, 1)]),
            Err(KernelStatus::InvalidDescriptor)
        ));
        assert!(matches!(
            core.preflight_freeze_threads_exact::<4>(&[thread(0, 2)]),
            Err(KernelStatus::StaleHandle)
        ));
        assert!(matches!(
            core.observe_frozen_threads_exact::<4>(&[thread(0, 1)]),
            Err(KernelStatus::WouldBlock)
        ));
        assert_eq!(core.registration_count(), 1);
        assert!(matches!(
            core.preflight_take_result(wait),
            Err(KernelStatus::WouldBlock)
        ));
    }

    #[test]
    fn exact_d90_wait_batch_revalidation_detects_terminal_drift_before_commit() {
        let mut core = core();
        let source = core.create_source().unwrap();
        let wait = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[spec(source, 0, 0x92)],
                Deadline::new(100, 9),
                Deadline::new(1, 9),
            )
            .unwrap(),
        );
        let batch = core
            .preflight_freeze_threads_exact::<4>(&[thread(0, 1)])
            .unwrap();
        core.cancel_wait(wait, CancelCause::Cancelled).unwrap();
        assert_eq!(
            core.revalidate_prepared_freeze_batch(&batch),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            core.preflight_take_result(wait).unwrap().result.status,
            KernelStatus::Cancelled
        );
    }

    fn two_spec_freeze_fixture() -> (
        Core,
        WaitId,
        WaitSourceId,
        WaitSourceId,
        PreparedWaitFreezeBatch<4>,
    ) {
        let mut core = core();
        let first = core.create_source().unwrap();
        let second = core.create_source().unwrap();
        let wait = prepared(
            core.prepare_wait(
                thread(0, 1),
                &[spec(first, 0, 0xa1), spec(second, 0, 0xa2)],
                Deadline::new(100, 9),
                Deadline::new(1, 9),
            )
            .unwrap(),
        );
        let freeze = core
            .preflight_freeze_threads_exact::<4>(&[thread(0, 1)])
            .unwrap();
        (core, wait, first, second, freeze)
    }

    fn assert_freeze_revalidation_rejects_without_mutation(
        core: &Core,
        freeze: &PreparedWaitFreezeBatch<4>,
    ) {
        let sources_before = core.sources;
        let waits_before = core.waits;
        let registrations_before = core.registrations;
        assert_eq!(
            core.revalidate_prepared_freeze_batch(freeze),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(core.sources, sources_before);
        assert_eq!(core.waits, waits_before);
        assert_eq!(core.registrations, registrations_before);
    }

    #[test]
    fn exact_d90_wait_batch_binds_canonical_registration_shape_not_only_count() {
        let (mut reordered, _, _, _, reordered_freeze) = two_spec_freeze_fixture();
        reordered.registrations.swap(0, 1);
        assert_eq!(
            reordered.revalidate_prepared_freeze_batch(&reordered_freeze),
            Ok(())
        );

        let (mut missing, _, _, _, missing_freeze) = two_spec_freeze_fixture();
        missing.registrations[1] = Registration::vacant();
        assert_freeze_revalidation_rejects_without_mutation(&missing, &missing_freeze);

        let (mut extra, _, _, _, extra_freeze) = two_spec_freeze_fixture();
        extra.registrations[2] = extra.registrations[0];
        assert_freeze_revalidation_rejects_without_mutation(&extra, &extra_freeze);

        let (mut duplicate, _, _, _, duplicate_freeze) = two_spec_freeze_fixture();
        duplicate.registrations[1] = duplicate.registrations[0];
        assert_freeze_revalidation_rejects_without_mutation(&duplicate, &duplicate_freeze);

        let (mut wrong_source, _, _, second, wrong_source_freeze) = two_spec_freeze_fixture();
        wrong_source.registrations[0].source = second;
        assert!(matches!(
            wrong_source.preflight_freeze_threads_exact::<4>(&[thread(0, 1)]),
            Err(KernelStatus::StalePermit)
        ));
        assert_freeze_revalidation_rejects_without_mutation(&wrong_source, &wrong_source_freeze);

        let (mut permuted, _, _, _, permuted_freeze) = two_spec_freeze_fixture();
        permuted.registrations[0].spec_index = 1;
        permuted.registrations[1].spec_index = 0;
        assert_freeze_revalidation_rejects_without_mutation(&permuted, &permuted_freeze);
    }

    #[test]
    fn exact_d90_wait_batch_commit_asserts_full_shape_before_first_detach() {
        let (mut core, _, _, second, freeze) = two_spec_freeze_fixture();
        core.registrations[0].source = second;
        let sources_before = core.sources;
        let waits_before = core.waits;
        let registrations_before = core.registrations;

        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            core.commit_prepared_freeze_batch(freeze);
        }));
        assert!(panicked.is_err());
        assert_eq!(core.sources, sources_before);
        assert_eq!(core.waits, waits_before);
        assert_eq!(core.registrations, registrations_before);
    }

    #[test]
    fn strict_event_revalidation_rejects_equal_count_registration_drift_without_mutation() {
        let (mut core, _, first, second, freeze) = two_spec_freeze_fixture();
        let event = core
            .preflight_wait_event_batch_after_prepared_freeze::<1, 4>(
                &[WaitEvent::PublishReadiness {
                    source: first,
                    readiness: 1,
                    terminal: true,
                }],
                &freeze,
            )
            .unwrap();
        core.registrations[0].source = second;
        let sources_before = core.sources;
        let waits_before = core.waits;
        let registrations_before = core.registrations;

        assert_eq!(
            core.revalidate_wait_event_batch_after_prepared_freeze(&event, &freeze),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(core.sources, sources_before);
        assert_eq!(core.waits, waits_before);
        assert_eq!(core.registrations, registrations_before);
    }

    #[test]
    fn production_freeze_token_stays_within_six_kibibytes() {
        let size = core::mem::size_of::<
            PreparedWaitFreezeBatch<{ crate::production_runtime::PRODUCTION_THREAD_SLOTS }>,
        >();
        assert!(
            size <= 6 * 1024,
            "production freeze token grew to {size} bytes"
        );
    }

    #[test]
    fn exact_d90_wait_batch_rejects_source_aba_without_mutation() {
        let (mut aba, _, first, _, freeze) = two_spec_freeze_fixture();
        match &mut aba.sources[first.slot as usize] {
            SourceSlot::Live { generation, .. } => *generation += 1,
            _ => panic!("fixture source must remain live"),
        }
        assert_freeze_revalidation_rejects_without_mutation(&aba, &freeze);
        assert!(matches!(
            aba.preflight_freeze_threads_exact::<4>(&[thread(0, 1)]),
            Err(KernelStatus::StalePermit)
        ));
    }

    #[test]
    fn prepared_freeze_event_exclusion_set_is_the_complete_threadkey_set() {
        let mut core = core();
        let source = core.create_source().unwrap();
        let waiting = prepared(
            core.prepare_wait(
                thread(1, 2),
                &[spec(source, 0, 0xb1)],
                Deadline::new(100, 9),
                Deadline::new(1, 9),
            )
            .unwrap(),
        );
        assert_eq!(
            core.commit_wait(waiting, Deadline::new(2, 9)),
            Ok(WaitCommit::Waiting)
        );
        let freeze = core
            .preflight_freeze_threads_exact::<4>(&[thread(0, 1), thread(1, 2)])
            .unwrap();
        assert_eq!(freeze.len(), 2);
        assert!(freeze.contains_thread(thread(0, 1)));
        assert!(freeze.contains_thread(thread(1, 2)));
        assert_eq!(freeze.active_wait(thread(0, 1)), None);
        assert_eq!(freeze.active_wait(thread(1, 2)), Some(waiting));
        let preview = core
            .preflight_wait_event_batch_after_prepared_freeze::<1, 4>(
                &[WaitEvent::PublishReadiness {
                    source,
                    readiness: 1,
                    terminal: true,
                }],
                &freeze,
            )
            .unwrap();
        assert_eq!(preview.excluded_thread_count, freeze.len());
        assert_eq!(preview.excluded_threads[0], thread(0, 1));
        assert_eq!(preview.excluded_threads[1], thread(1, 2));
        assert_eq!(
            core.revalidate_wait_event_batch_after_prepared_freeze(&preview, &freeze),
            Ok(())
        );

        let permuted = core
            .preflight_freeze_threads_exact::<4>(&[thread(1, 2), thread(0, 1)])
            .unwrap();
        assert_eq!(
            core.revalidate_wait_event_batch_after_prepared_freeze(&preview, &permuted),
            Err(KernelStatus::StalePermit)
        );
        let omitted = core
            .preflight_freeze_threads_exact::<4>(&[thread(1, 2)])
            .unwrap();
        assert_eq!(
            core.revalidate_wait_event_batch_after_prepared_freeze(&preview, &omitted),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn observe_terminal_snapshot_commit_does_not_assign_source_state() {
        let mut core = core();
        let source = core.create_source().unwrap();
        assert!(core
            .publish_terminal_readiness(source, 7)
            .unwrap()
            .as_slice()
            .is_empty());
        let preview = core
            .preflight_wait_event_batch::<1>(&[WaitEvent::ObserveTerminalSnapshot {
                source,
                readiness: 7,
            }])
            .unwrap();
        let before = core.sources[source.slot as usize];
        let source_ptr = core::ptr::addr_of!(core.sources[source.slot as usize]);
        assert!(core.commit_wait_event_batch(preview).as_slice().is_empty());
        assert_eq!(core.sources[source.slot as usize], before);
        assert_eq!(
            core::ptr::addr_of!(core.sources[source.slot as usize]),
            source_ptr
        );
    }

    #[test]
    fn wait_event_commit_tail_is_result_free_and_skips_observe_writes() {
        let source = include_str!("wait.rs");
        let start = source
            .find("pub(crate) fn commit_wait_event_batch_in_place<const EVENTS: usize>(")
            .unwrap();
        let end = source[start..]
            .find("pub(crate) fn commit_wait_event_batch<const EVENTS: usize>(")
            .map(|offset| start + offset)
            .unwrap();
        let tail = &source[start..end];
        assert!(!tail.contains("publish_readiness("));
        assert!(!tail.contains("publish_terminal_readiness("));
        assert!(!tail.contains("destroy_source("));
        assert!(!tail.contains("preflight_take_result("));
        assert!(!tail.contains("locate_source("));
        assert!(!tail.contains("locate_wait("));
        assert!(tail.contains("WaitEvent::ObserveTerminalSnapshot"));
        let observe = tail.find("WaitEvent::ObserveTerminalSnapshot").unwrap();
        let observe_arm = &tail[observe..];
        assert!(
            !observe_arm[..observe_arm.find("WaitEvent::PublishReadiness").unwrap()]
                .contains("self.sources[slot] = ")
        );
    }

    #[test]
    fn terminal_publish_in_place_does_not_copy_the_registration_table() {
        let source = include_str!("wait.rs");
        let start = source
            .find("pub(crate) fn commit_publish_terminal_readiness_in_place(")
            .expect("in-place terminal publish must remain source-visible");
        let end = source[start..]
            .find("pub(crate) fn preflight_publish_terminal_readiness(")
            .map(|offset| start + offset)
            .expect("in-place terminal publish must have a bounded body");
        let tail = &source[start..end];
        assert!(!tail.contains("let registrations = self.registrations"));
        assert!(tail.contains("for index in 0..REGISTRATIONS"));
    }
}
