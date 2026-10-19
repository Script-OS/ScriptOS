//! The original ordinary PermitSlot owns its one real WaitCore source. This module
//! performs no allocation and stores no second readiness sequence or owner registry.

use super::*;
use crate::wait::WaitSourceId;
use shared::kernel_abi::{
    START_PERMIT_READY_COMMIT_ELIGIBLE, START_PERMIT_READY_MASK, START_PERMIT_READY_TERMINAL,
};

#[must_use = "ordinary permit terminal readiness must commit with its lifecycle transition"]
pub(crate) struct PreparedOrdinaryStartPermitWaitTerminal {
    permit: ObjectRef,
    source: WaitSourceId,
    snapshot: (u64, u32),
}

impl PreparedOrdinaryStartPermitWaitTerminal {
    pub(super) const fn permit(&self) -> ObjectRef {
        self.permit
    }

    /// A joint Wait batch borrows the event, retaining this token's permit binding until
    /// the enclosing lifecycle composite has revalidated it before its first effect.
    pub(crate) const fn event(&self) -> crate::wait::WaitEvent {
        crate::wait::WaitEvent::PublishReadiness {
            source: self.source,
            readiness: START_PERMIT_READY_TERMINAL,
            terminal: true,
        }
    }
}

#[must_use = "ordinary permit source destruction must precede its last observation Close"]
pub(crate) struct PreparedOrdinaryStartPermitWaitDestroy {
    permit: ObjectRef,
    source: WaitSourceId,
    snapshot: (u64, u32),
}

impl<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
    > StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>
{
    pub(super) fn ordinary_start_permit_has_wait_source(&self, permit: ObjectRef) -> bool {
        let Ok(slot) = self.locate_permit(permit) else {
            return false;
        };
        match self.permits[slot] {
            PermitSlot::Prepared {
                ordinary_wait_source,
                ..
            }
            | PermitSlot::Consumed {
                ordinary_wait_source,
                ..
            }
            | PermitSlot::Aborted {
                ordinary_wait_source,
                ..
            } => ordinary_wait_source.is_some(),
            _ => false,
        }
    }

    /// Resolve only the source already retained by this exact ordinary permit. Native
    /// Wait authorization and original raw/custody checks belong to the outer composite.
    pub(crate) fn resolve_ordinary_start_permit_wait_source(
        &self,
        permit: ObjectRef,
        interests: u32,
    ) -> Result<WaitSourceId, KernelStatus> {
        if interests == 0 || interests & !START_PERMIT_READY_MASK != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let slot = self
            .locate_permit(permit)
            .map_err(map_permit_locate_error)?;
        let source = match self.permits[slot] {
            PermitSlot::Prepared {
                issuer: PermitIssuer::Assembler { .. },
                boot_observation: BootPermitObservation::Ordinary,
                ordinary_wait_source,
                ..
            } => ordinary_wait_source,
            PermitSlot::Consumed {
                fact,
                observation_open: true,
                ordinary_wait_source,
                ..
            } if matches!(fact.issuer, PermitIssuer::Assembler { .. })
                && !matches!(fact.context.subject, ExecutionSubject::BootRoot { .. }) =>
            {
                ordinary_wait_source
            }
            PermitSlot::Aborted {
                issuer: PermitIssuer::Assembler { .. },
                observation_open: true,
                ordinary_wait_source,
                ..
            } => ordinary_wait_source,
            _ => return Err(KernelStatus::OperationDenied),
        };
        source.ok_or(KernelStatus::OperationDenied)
    }

    /// Bind a source that Root already created and published COMMIT_ELIGIBLE on. The real
    /// WaitCore snapshot and original permit arena prevent source aliasing or invented levels.
    pub(crate) fn bind_ordinary_start_permit_wait_source<
        const WT: usize,
        const WS: usize,
        const WR: usize,
    >(
        &mut self,
        permit: ObjectRef,
        source: WaitSourceId,
        waits: &WaitCore<WT, WS, WR>,
    ) -> Result<(), KernelStatus> {
        let slot = self
            .locate_permit(permit)
            .map_err(map_permit_locate_error)?;
        match self.permits[slot] {
            PermitSlot::Prepared {
                issuer: PermitIssuer::Assembler { .. },
                boot_observation: BootPermitObservation::Ordinary,
                coordinator: None,
                ordinary_wait_source: None,
                ..
            } => {}
            _ => return Err(KernelStatus::OperationDenied),
        }
        self.ordinary_start_permit_retained_space(permit)?
            .ok_or(KernelStatus::StalePermit)?;
        let (sequence, readiness) = waits.source_snapshot(source)?;
        if sequence == 0 || sequence == u64::MAX || readiness != START_PERMIT_READY_COMMIT_ELIGIBLE
        {
            return Err(KernelStatus::StalePermit);
        }
        waits.preflight_destroy_unregistered_source(source)?;
        for state in &self.permits {
            let held = match state {
                PermitSlot::Prepared {
                    ordinary_wait_source,
                    ..
                }
                | PermitSlot::Consumed {
                    ordinary_wait_source,
                    ..
                }
                | PermitSlot::Aborted {
                    ordinary_wait_source,
                    ..
                } => *ordinary_wait_source,
                _ => None,
            };
            if held == Some(source) {
                return Err(KernelStatus::StalePermit);
            }
        }
        match &mut self.permits[slot] {
            PermitSlot::Prepared {
                ordinary_wait_source,
                ..
            } => {
                *ordinary_wait_source = Some(source);
            }
            _ => unreachable!("ordinary source bind retains the same Prepared permit"),
        }
        Ok(())
    }

    /// Fix the real source before the enclosing lifecycle Commit/Abort has effects. A
    /// terminal retry is exact and never fabricates an ordinary N+1 sequence.
    pub(crate) fn preflight_ordinary_start_permit_wait_terminal<
        const WT: usize,
        const WS: usize,
        const WR: usize,
    >(
        &self,
        permit: ObjectRef,
        waits: &WaitCore<WT, WS, WR>,
    ) -> Result<PreparedOrdinaryStartPermitWaitTerminal, KernelStatus> {
        let source =
            self.resolve_ordinary_start_permit_wait_source(permit, START_PERMIT_READY_MASK)?;
        let snapshot = waits.source_snapshot(source)?;
        let eligible = snapshot.0 != 0
            && snapshot.0 != u64::MAX
            && snapshot.1 == START_PERMIT_READY_COMMIT_ELIGIBLE;
        if !eligible && snapshot != (u64::MAX, START_PERMIT_READY_TERMINAL) {
            return Err(KernelStatus::StalePermit);
        }
        waits.preflight_publish_terminal_readiness(source, START_PERMIT_READY_TERMINAL)?;
        Ok(PreparedOrdinaryStartPermitWaitTerminal {
            permit,
            source,
            snapshot,
        })
    }

    /// Preserve the original permit/source/snapshot binding when a composite borrows
    /// its event for the joint Wait batch rather than using the standalone commit.
    pub(super) fn revalidate_ordinary_start_permit_wait_terminal<
        const WT: usize,
        const WS: usize,
        const WR: usize,
    >(
        &self,
        prepared: &PreparedOrdinaryStartPermitWaitTerminal,
        waits: &WaitCore<WT, WS, WR>,
    ) -> Result<(), KernelStatus> {
        let current = self.preflight_ordinary_start_permit_wait_terminal(prepared.permit, waits)?;
        if current.source != prepared.source || current.snapshot != prepared.snapshot {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// Publish only after the original lifecycle transition is terminal. Every wake is
    /// appended into Root's batch for the original scheduler path; none are discarded.
    pub(crate) fn commit_ordinary_start_permit_wait_terminal<
        const WT: usize,
        const WS: usize,
        const WR: usize,
    >(
        &self,
        waits: &mut WaitCore<WT, WS, WR>,
        prepared: PreparedOrdinaryStartPermitWaitTerminal,
        wakes: &mut WakeBatch<WT>,
    ) {
        self.preflight_ordinary_start_permit_terminal_release(prepared.permit)
            .expect("ordinary readiness follows the real terminal lifecycle transition");
        assert_eq!(
            self.resolve_ordinary_start_permit_wait_source(
                prepared.permit,
                START_PERMIT_READY_MASK,
            )
            .expect("terminal source remains in its original PermitSlot"),
            prepared.source
        );
        assert_eq!(
            waits
                .source_snapshot(prepared.source)
                .expect("terminal source remains live in the same WaitCore"),
            prepared.snapshot
        );
        waits
            .preflight_publish_terminal_readiness(prepared.source, START_PERMIT_READY_TERMINAL)
            .expect("terminal source snapshot was preflighted before lifecycle effects");
        waits.commit_publish_terminal_readiness_in_place(
            prepared.source,
            START_PERMIT_READY_TERMINAL,
            wakes,
        );
    }

    /// Close cannot destroy an eligible source or strand a waiter. Terminal publication
    /// must already have detached every original registration and exposed its wakes.
    pub(crate) fn preflight_ordinary_start_permit_wait_destroy<
        const WT: usize,
        const WS: usize,
        const WR: usize,
    >(
        &self,
        permit: ObjectRef,
        waits: &WaitCore<WT, WS, WR>,
    ) -> Result<PreparedOrdinaryStartPermitWaitDestroy, KernelStatus> {
        self.preflight_ordinary_start_permit_terminal_release(permit)?;
        let source =
            self.resolve_ordinary_start_permit_wait_source(permit, START_PERMIT_READY_MASK)?;
        waits.preflight_destroy_terminal_source(source, START_PERMIT_READY_TERMINAL)?;
        let snapshot = waits.source_snapshot(source)?;
        Ok(PreparedOrdinaryStartPermitWaitDestroy {
            permit,
            source,
            snapshot,
        })
    }

    /// Destroy the original source before mechanical observation release can recycle the
    /// permit. Return the actual WaitCore batch, even though the preflight proved it empty.
    #[must_use = "consume the original WaitCore destruction wakes through the scheduler"]
    pub(crate) fn commit_ordinary_start_permit_wait_destroy<
        const WT: usize,
        const WS: usize,
        const WR: usize,
    >(
        &mut self,
        waits: &mut WaitCore<WT, WS, WR>,
        prepared: PreparedOrdinaryStartPermitWaitDestroy,
    ) -> WakeBatch<WT> {
        self.preflight_ordinary_start_permit_terminal_release(prepared.permit)
            .expect("source destruction retains the exact terminal observation");
        assert_eq!(
            self.resolve_ordinary_start_permit_wait_source(
                prepared.permit,
                START_PERMIT_READY_MASK,
            )
            .expect("source destruction retains the original PermitSlot"),
            prepared.source
        );
        assert_eq!(
            waits
                .source_snapshot(prepared.source)
                .expect("source destruction retains its exact WaitCore generation"),
            prepared.snapshot
        );
        waits
            .preflight_destroy_terminal_source(prepared.source, START_PERMIT_READY_TERMINAL)
            .expect("ordinary Close preflight proved terminal and registration-free");
        let wakes = waits
            .destroy_source(prepared.source)
            .expect("ordinary source destruction has an infallible same-gate tail");
        assert!(
            wakes.as_slice().is_empty(),
            "preflight excluded all original waiters"
        );
        let slot = self
            .locate_permit(prepared.permit)
            .expect("source destruction precedes permit observation recycling");
        match &mut self.permits[slot] {
            PermitSlot::Consumed {
                ordinary_wait_source,
                ..
            }
            | PermitSlot::Aborted {
                ordinary_wait_source,
                ..
            } => {
                assert_eq!(*ordinary_wait_source, Some(prepared.source));
                *ordinary_wait_source = None;
            }
            _ => unreachable!("ordinary Close destroys only a terminal permit source"),
        }
        wakes
    }
}
