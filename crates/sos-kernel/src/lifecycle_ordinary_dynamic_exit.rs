//! Rootless ordinary D90 operation proofs. Generation/current admission and the
//! terminal-stack switch belong to Runtime; no BootRoot fact is minted here.

use super::*;
use crate::endpoint::{EndpointAuthority, PreparedProviderClosingBatch,
    ProviderClosingBatchDisposition};
use crate::wait::{PreparedWaitEventBatch, WaitEvent, WaitSourceId};

pub(crate) const ORDINARY_DYNAMIC_D90_WAIT_EVENTS: usize =
    shared::boot_bundle::MAX_BOOT_ROOTS * 2;

/// A fresh original child's one-shot freeze/Closing/event transaction. This is
/// transient scratch, never an owner registry, phase cursor or boot ledger row.
#[must_use = "dynamic D90 must commit once under the original terminal gate"]
pub(crate) struct PreparedOrdinaryDynamicD90<
    const THREADS: usize, const ENDPOINTS: usize,
    const WAIT_THREADS: usize,
> {
    lifecycle: PreparedD90ExitFreeze<0, THREADS>,
    provider: PreparedProviderClosingBatch<ENDPOINTS>,
    waits: PreparedWaitEventBatch<WAIT_THREADS, ORDINARY_DYNAMIC_D90_WAIT_EVENTS>,
}

impl<const T: usize, const E: usize, const WT: usize>
    PreparedOrdinaryDynamicD90<T, E, WT>
{
    pub(crate) fn process(&self) -> ObjectRef { self.lifecycle.process() }
    pub(crate) fn threads(&self) -> &[ThreadKey] { self.lifecycle.threads() }
    pub(crate) fn expected_fact_ref(&self) -> &TerminationFact {
        self.lifecycle.expected_termination_fact_ref()
    }
    pub(crate) fn wait_event_batch(&self) -> &PreparedWaitEventBatch<WT, ORDINARY_DYNAMIC_D90_WAIT_EVENTS> { &self.waits }
    pub(crate) fn wait_preview(&self) -> &WakeBatch<WT> { self.waits.wakes() }
}

impl<
    const P: usize, const T: usize, const Q: usize, const H: usize,
    const AS: usize, const A: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>, const V: usize,
> StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>
{
    /// Prepare directly in disjoint caller scratch. Every Result belongs before
    /// the terminal-stack switch and before the first irreversible mutation.
    /// On error the partially initialized output must be discarded, never read.
    /// Runtime authenticates cause/actor, current execution (or inactive kernel
    /// kill), generation health and nonmembership in the actual BootRoot ledger.
    #[allow(clippy::too_many_arguments)]
    pub(crate) unsafe fn prepare_ordinary_dynamic_d90_into<
        const E: usize, const EQ: usize,
        const WT: usize, const WS: usize, const WR: usize,
    >(
        &self,
        lease: &OrdinaryCreatorLease,
        start: &StartFact,
        exit: ExitOperationId,
        cause: TerminationCause,
        actor: TerminationActor,
        status: u64,
        endpoints: &EndpointAuthority<'_, E, EQ, WT, WS, WR>,
        fault: &FaultDispatchAuthority<T, AS, MAX_LAYOUT_MAPPINGS>,
        #[cfg(feature = "c4-memory-import")]
        source_coverage: Option<crate::objects::SourceD90Coverage>,
        output: *mut PreparedOrdinaryDynamicD90<T, E, WT>,
    ) -> Result<(), KernelStatus> {
        self.preflight_ordinary_live_execution(lease, start)?;
        if cause == TerminationCause::StartFailed {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let lifecycle_slot = core::ptr::addr_of_mut!((*output).lifecycle);
        self.prepare_d90_exit_freeze_with_sources_into(
            fault, start.process, exit, cause, actor, status, endpoints.wait_core(),
            #[cfg(feature = "c4-memory-import")]
            source_coverage,
            lifecycle_slot,
        )?;
        let lifecycle = &*lifecycle_slot;
        if lifecycle.is_replay() || lifecycle.process() != start.process {
            return Err(KernelStatus::StalePermit);
        }
        let expected = lifecycle.expected_termination_fact_ref();
        if expected.process != start.process || expected.lifecycle_epoch != start.lifecycle_epoch
            || expected.address_space != Some(start.address_space)
            || expected.context != Some(start.context)
            || expected.exit != exit || expected.cause != cause
            || expected.actor != actor || expected.status != status
        {
            return Err(KernelStatus::StalePermit);
        }
        let provider_slot = core::ptr::addr_of_mut!((*output).provider);
        endpoints.preflight_begin_provider_death_into(start.process, provider_slot)?;
        let provider = &*provider_slot;
        // Dynamic providers have no fixed boot roster. A sticky IPC obligation
        // may remain after all Endpoints close; its empty receipt still must be
        // completed later. An already-Closing provider on a fresh Live exit is
        // a torn transaction, not a state this producer is allowed to repair.
        let provider_shape = match provider.disposition() {
            ProviderClosingBatchDisposition::NoEndpoints =>
                provider.matched_endpoint_count() == 0 && provider.newly_closing_count() == 0,
            ProviderClosingBatchDisposition::Fresh => lifecycle.requires_ipc_reclaim()
                && provider.matched_endpoint_count() != 0
                && provider.newly_closing_count() == provider.matched_endpoint_count(),
            ProviderClosingBatchDisposition::AlreadyClosing => false,
        };
        if !provider_shape || lifecycle.ipc_reclaim_complete() {
            return Err(KernelStatus::WrongState);
        }
        let mut events = [WaitEvent::DestroySource {
            source: WaitSourceId { slot: u32::MAX, generation: 0 },
        }; ORDINARY_DYNAMIC_D90_WAIT_EVENTS];
        let count = provider.destroy_events().len();
        if count > ORDINARY_DYNAMIC_D90_WAIT_EVENTS { return Err(KernelStatus::ResourceExhausted); }
        for (index, event) in provider.destroy_events().enumerate() { events[index] = event; }
        // The original Life freeze is a real shadow precondition for the same
        // WaitCore, including a current/Waiting thread's exact WaitId.
        endpoints.wait_core().preflight_wait_event_batch_after_prepared_freeze_into(
            &events[..count], lifecycle.wait_freeze(),
            core::ptr::addr_of_mut!((*output).waits),
        )?;
        Ok(())
    }

    /// Final same-gate checks before switching to the terminal stack. Runtime
    /// rechecks health/current, the actual retained lease and successor/VM proof.
    pub(crate) fn revalidate_ordinary_dynamic_d90<
        const E: usize, const EQ: usize,
        const WT: usize, const WS: usize, const WR: usize,
    >(
        &self,
        lease: &OrdinaryCreatorLease,
        endpoints: &EndpointAuthority<'_, E, EQ, WT, WS, WR>,
        fault: &FaultDispatchAuthority<T, AS, MAX_LAYOUT_MAPPINGS>,
        prepared: &PreparedOrdinaryDynamicD90<T, E, WT>,
    ) -> Result<(), KernelStatus> {
        let start = self.start_fact_ref(prepared.process())?;
        self.preflight_ordinary_live_execution(lease, start)?;
        if prepared.lifecycle.is_replay()
            || prepared.expected_fact_ref().lifecycle_epoch != start.lifecycle_epoch
            || prepared.expected_fact_ref().address_space != Some(start.address_space)
            || prepared.expected_fact_ref().context != Some(start.context)
        {
            return Err(KernelStatus::StalePermit);
        }
        self.revalidate_d90_exit_freeze_without_child_abort(
            fault, &prepared.lifecycle, endpoints.wait_core(),
        )?;
        endpoints.revalidate_begin_provider_death(&prepared.provider)?;
        endpoints.wait_core().revalidate_wait_event_batch_after_prepared_freeze(
            &prepared.waits, prepared.lifecycle.wait_freeze(),
        )
    }

    /// Mechanical in-place post-switch tail. A successful same-gate revalidation
    /// and publication/VM preflight must already exist. Do not rediscover owners,
    /// return large facts, allocate, or run fallible authorization after freeze.
    pub(crate) unsafe fn commit_prevalidated_ordinary_dynamic_d90_in_place<
        const E: usize, const EQ: usize,
        const WT: usize, const WS: usize, const WR: usize,
    >(
        &mut self,
        endpoints: &mut EndpointAuthority<'_, E, EQ, WT, WS, WR>,
        fault: &mut FaultDispatchAuthority<T, AS, MAX_LAYOUT_MAPPINGS>,
        prepared: *mut PreparedOrdinaryDynamicD90<T, E, WT>,
    ) {
        let prepared = &mut *prepared;
        assert!(!prepared.lifecycle.is_replay());
        self.commit_d90_exit_freeze_without_child_abort_in_place(
            fault, &mut prepared.lifecycle, endpoints.wait_core_mut(),
        );
        endpoints.commit_begin_provider_death_state_only_in_place(&mut prepared.provider);
        endpoints.wait_core_mut().commit_wait_event_batch_in_place(&mut prepared.waits);
    }
}
