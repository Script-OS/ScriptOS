//! Publish the views already retained by the original ordinary AS slot.
//! The temporary lease below borrows its exact stored identity; it is never
//! returned to a caller or retained beside the original slot.
use super::*;
use crate::lifecycle::OrdinaryInitialViewOwner;

#[must_use = "publish retained views in the same StartCommit authority gate"]
pub(crate) struct PreparedOrdinaryInitialPublish<const VIEWS: usize> {
    owner: OrdinaryInitialViewOwner,
    publish: PreparedInitialPublish<VIEWS>,
}

impl<const T: usize, const AS: usize, const VIEWS: usize>
    FaultDispatchAuthority<T, AS, VIEWS>
{
    fn ordinary_unpublished_view_lease(
        &self,
        owner: OrdinaryInitialViewOwner,
    ) -> Result<UnpublishedViewLease<VIEWS>, KernelStatus> {
        self.retained_ordinary_initial_views(owner)?;
        let space = owner.address_space();
        let slot = &self.address_spaces[space.slot as usize];
        Ok(UnpublishedViewLease {
            slot: space.slot,
            generation: space.generation,
            pager_mode: slot.pager_mode.ok_or(KernelStatus::StaleHandle)?,
            digest: slot.initial_view_digest,
            count: slot.initial_view_count,
            epochs: installed_epochs(&slot.views),
        })
    }

    pub(crate) fn preflight_publish_ordinary_initial_views(
        &self,
        owner: OrdinaryInitialViewOwner,
        thread: ThreadKey,
        process: ObjectRef,
        lifecycle_epoch: LifecycleEpoch,
        origin: FaultOrigin,
    ) -> Result<PreparedOrdinaryInitialPublish<VIEWS>, KernelStatus> {
        if !matches!(origin.subject, ExecutionSubject::User(_) | ExecutionSubject::System { .. }) {
            return Err(KernelStatus::OperationDenied);
        }
        let lease = self.ordinary_unpublished_view_lease(owner)?;
        if !matches!(lease.pager_mode(), InitialPagerMode::ServicePager(_)) {
            return Err(KernelStatus::OperationDenied);
        }
        let publish = self.preflight_publish_initial_views(
            &lease, thread, process, lifecycle_epoch, origin,
        )?;
        Ok(PreparedOrdinaryInitialPublish { owner, publish })
    }

    pub(crate) fn commit_publish_ordinary_initial_views(
        &mut self,
        prepared: PreparedOrdinaryInitialPublish<VIEWS>,
    ) {
        let lease = self.ordinary_unpublished_view_lease(prepared.owner)
            .expect("same StartCommit gate preserves the original retained view identity");
        self.commit_publish_initial_views(lease, prepared.publish);
        self.address_spaces[prepared.owner.address_space().slot as usize]
            .retained_ordinary_views = None;
    }
}
