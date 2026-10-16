//! A PrivateImage remains Reserved through Materialize/Init and unknown Ack.
//! Its exact original page becomes OwnedInitialized only on authenticated InitAck.
use super::*;
use crate::{
    boot_resident_gateway::OrdinaryPrivateInitReceipt,
    lifecycle::MappingPopulation,
    memory_control::ordinary_private::{
        OrdinaryPrivateInstallWindow, OrdinaryPrivatePage, OrdinaryPrivatePreserveReleased,
    },
};
use shared::workspace_memory_gateway::{
    MemoryMethod, WorkspaceMemoryAction, WorkspaceResidentPage,
};

impl<const P: usize, const A: usize> ResidentPageAuthority<P, A> {
    fn retained_private_shape(record: MappingRecord) -> bool {
        match (record.binding.kind, record.population) {
            (MappingObjectKind::Anonymous, MappingPopulation::FullyMapped) => {
                record.guard_low_size == 0 && record.guard_high_size == 0
            }
            (MappingObjectKind::Stack, MappingPopulation::DownwardStack { committed_size }) => {
                committed_size == record.size
                    && record.guard_low_size != 0
                    && record.guard_high_size != 0
            }
            _ => false,
        }
    }

    fn private_install_site(
        window: &OrdinaryPrivateInstallWindow<'_>,
        index: u64,
        record: MappingRecord,
        view: KernelMappingView,
        gva: u64,
    ) -> Result<(AnonymousResidentPageIdentity, ResidentAttachment), KernelStatus> {
        let identity = window.identity(index)?;
        let request = window.request();
        let end = record
            .base
            .checked_add(record.size)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if record != window.record()
            || !view.matches_record(record)
            || view.state != MappingViewState::Active
            || !Self::retained_private_shape(record)
            || record.binding.share != PageShareMode::Private
            || record.binding.security_class != MemorySecurityClass::Ordinary
            || request.method != MemoryMethod::PreserveCommit
            || request.boot_generation != identity.boot_generation.raw()
            || request.object.slot != identity.object.slot
            || request.object.generation != identity.object.generation
            || request.mapping.id != record.id.raw()
            || request.range.base_page != 0
            || request.range.page_count != window.page_count()
            || request.range.page_count.checked_mul(vm::PAGE_SIZE) != Some(record.size)
            || gva < record.base
            || gva >= end
            || gva & (vm::PAGE_SIZE - 1) != 0
            || index != (gva - record.base) / vm::PAGE_SIZE
            || view.object_page_base.checked_add(index) != Some(identity.page_index)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok((
            identity,
            ResidentAttachment {
                address_space: window.owner().address_space(),
                mapping: record.id,
                mapping_epoch: view.epoch,
                gva,
                charge_owner: record.charge_owner,
            },
        ))
    }

    /// Read the identity held by the exact D130 Detached slot. Non-Anonymous detached pages
    /// are valid for other cleanup owners and return None; malformed Anonymous lineage fails.
    pub(crate) fn detached_ordinary_private_identity(
        &self,
        teardown_key: ResidentTeardownKey,
        page: vm::ResidentPageId,
    ) -> Result<Option<AnonymousResidentPageIdentity>, KernelStatus> {
        let Some(ResidentPageSlot::Detached { fact }) =
            self.pages.get(page.slot_for_authority() as usize)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if fact.page() != page || fact.teardown_key() != teardown_key {
            return Err(KernelStatus::StalePermit);
        }
        let ResidentBackingOrigin::Anonymous {
            generation,
            lease_epoch,
        } = fact.origin
        else {
            return Ok(None);
        };
        if fact.disposition() != ResidentDetachDispositionKind::RequiresScrub
            || fact.remaining_attachment_count() != 0
            || fact.detached_attachment_count() != 1
            || fact.backing_operation() == 0
            || lease_epoch == 0
            || fact.claims.source != ResidentPageSource::OwnedInitialized
            || fact.resolved().resident_id() != page
            || vm::ResolvedResidentPage::new(page, fact.resolved().gpa_for_authority())
                != Some(fact.resolved())
        {
            return Err(KernelStatus::StalePermit);
        }
        let boot_generation =
            BootGenerationId::new(generation.raw()).ok_or(KernelStatus::StalePermit)?;
        Ok(Some(AnonymousResidentPageIdentity {
            boot_generation,
            operation_id: fact.backing_operation(),
            object: fact.claims.object,
            page_index: fact.claims.object_page_index,
        }))
    }

    /// Local Reserved/Live page closure is allowed before Preserve Release. A detached page
    /// remains under the original D130 cursor and is reported as `None` without mutation.
    pub(crate) fn preflight_ordinary_private_local_page_close(
        &self,
        identity: AnonymousResidentPageIdentity,
        workspace: shared::device_gateway::WorkspaceResourceIdentity,
        space: AddressSpaceId,
        mapping: MappingRecord,
    ) -> Result<Option<vm::ResidentPageId>, KernelStatus> {
        if !Self::retained_private_shape(mapping)
            || mapping.binding.share != PageShareMode::Private
            || !mapping.read
            || !mapping.write
            || mapping.execute
            || mapping.content_sealed
        {
            return Err(KernelStatus::StalePermit);
        }
        let page = self.anonymous_page(identity)?;
        let slot = self
            .pages
            .get(page.slot_for_authority() as usize)
            .ok_or(KernelStatus::StaleHandle)?;
        match slot {
            ResidentPageSlot::AnonymousReserved {
                generation,
                identity: found,
                closing: false,
            } if *generation == page.generation_for_authority() && *found == identity => {
                Ok(Some(page))
            }
            ResidentPageSlot::Live {
                generation,
                origin:
                    ResidentBackingOrigin::Anonymous {
                        generation: found_generation,
                        ..
                    },
                backing_operation,
                claims,
                hivebase_workspace,
                private_owner,
                attachments,
                mutation: ResidentLocalMutation::Idle,
                dma_pin_prepared: None,
                dma_pin: None,
                bulk_custody: None,
                ..
            } if *generation == page.generation_for_authority()
                && *found_generation == identity.boot_generation
                && *backing_operation == identity.operation_id
                && claims.object == identity.object
                && claims.object_page_index == identity.page_index
                && claims.share == PageShareMode::Private
                && claims.share == mapping.binding.share
                && claims.security_class == mapping.binding.security_class
                && claims.security_scope == mapping.binding.security_scope
                && claims.workspace == mapping.binding.workspace
                && *hivebase_workspace == workspace
                && private_owner.is_none_or(|owner| owner == space)
                && attachments.iter().all(Option::is_none) =>
            {
                Ok(Some(page))
            }
            ResidentPageSlot::Detached { fact }
                if fact.page() == page
                    && fact.backing_operation() == identity.operation_id
                    && fact.disposition() == ResidentDetachDispositionKind::RequiresScrub
                    && fact.remaining_attachment_count() == 0
                    && fact.hivebase_workspace() == workspace
                    && matches!(fact.origin,
                        ResidentBackingOrigin::Anonymous { generation, lease_epoch }
                            if generation == identity.boot_generation && lease_epoch != 0)
                    && fact.claims.object == identity.object
                    && fact.claims.object_page_index == identity.page_index
                    && fact.claims.share == PageShareMode::Private
                    && fact.claims.security_class == mapping.binding.security_class
                    && fact.claims.security_scope == mapping.binding.security_scope
                    && fact.claims.workspace == mapping.binding.workspace
                    && fact.resolved().resident_id() == page =>
            {
                Ok(None)
            }
            ResidentPageSlot::AnonymousReserved { closing: true, .. } => Ok(None),
            _ => Err(KernelStatus::WouldBlock),
        }
    }

    /// Exact replay readback of the page's original retained zero-PTE install marker.
    pub(crate) fn inspect_retained_private_install(
        &self,
        window: &OrdinaryPrivateInstallWindow<'_>,
        index: u64,
        record: MappingRecord,
        view: KernelMappingView,
        gva: u64,
    ) -> Result<vm::ResolvedResidentPage, KernelStatus> {
        let (identity, expected) = Self::private_install_site(window, index, record, view, gva)?;
        let page = self.anonymous_page(identity)?;
        let Some(ResidentPageSlot::Live {
            generation,
            origin:
                ResidentBackingOrigin::Anonymous {
                    generation: found_generation,
                    lease_epoch,
                },
            backing_operation,
            claims,
            hivebase_workspace,
            resolved,
            seal_epoch,
            mutation,
            private_owner,
            attachments,
            dma_pin_prepared,
            dma_pin,
            bulk_custody,
            ..
        }) = self.pages.get(page.slot_for_authority() as usize)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if *generation != page.generation_for_authority()
            || *found_generation != identity.boot_generation
            || *lease_epoch == 0
            || *backing_operation != identity.operation_id
            || *hivebase_workspace != window.request().workspace
            || *seal_epoch != 0
            || claims.object != record.binding.object
            || claims.object_page_index != index
            || claims.share != PageShareMode::Private
            || claims.security_class != record.binding.security_class
            || claims.security_scope != record.binding.security_scope
            || claims.workspace != record.binding.workspace
            || claims.source != ResidentPageSource::OwnedInitialized
            || *private_owner != Some(expected.address_space)
            || *mutation != ResidentLocalMutation::RetainedInitialInstall(expected)
            || attachments.iter().any(Option::is_some)
            || dma_pin_prepared.is_some()
            || dma_pin.is_some()
            || bulk_custody.is_some()
            || resolved.resident_id() != page
            || vm::ResolvedResidentPage::new(page, resolved.gpa_for_authority()) != Some(*resolved)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(*resolved)
    }

    /// Fresh prepare accepts only the original Idle RP mutation lane and authentic initialized
    /// page; layout publication separately retains its Prepared token before a PTE is published.
    pub(crate) fn prepare_private_initial_install(
        &mut self,
        window: &OrdinaryPrivateInstallWindow<'_>,
        index: u64,
        address_space: AddressSpaceId,
        record: MappingRecord,
        view: KernelMappingView,
        gva: u64,
    ) -> Result<PreparedResidentInstall, KernelStatus> {
        let (identity, expected) = Self::private_install_site(window, index, record, view, gva)?;
        if expected.address_space != address_space {
            return Err(KernelStatus::OperationDenied);
        }
        let page = self.anonymous_page(identity)?;
        let Some(ResidentPageSlot::Live {
            generation,
            origin:
                ResidentBackingOrigin::Anonymous {
                    generation: found_generation,
                    lease_epoch,
                },
            backing_operation,
            claims,
            hivebase_workspace,
            resolved,
            seal_epoch,
            mutation,
            private_owner,
            attachments,
            dma_pin_prepared,
            dma_pin,
            bulk_custody,
            ..
        }) = self.pages.get(page.slot_for_authority() as usize)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if *generation != page.generation_for_authority()
            || *found_generation != identity.boot_generation
            || *lease_epoch == 0
            || *backing_operation != identity.operation_id
            || *hivebase_workspace != window.request().workspace
            || *seal_epoch != 0
            || claims.object != record.binding.object
            || claims.object_page_index != index
            || claims.share != PageShareMode::Private
            || claims.security_class != record.binding.security_class
            || claims.security_scope != record.binding.security_scope
            || claims.workspace != record.binding.workspace
            || claims.source != ResidentPageSource::OwnedInitialized
            || (*private_owner).is_some_and(|owner| owner != address_space)
            || *mutation != ResidentLocalMutation::Idle
            || attachments.iter().any(Option::is_some)
            || dma_pin_prepared.is_some()
            || dma_pin.is_some()
            || bulk_custody.is_some()
            || resolved.resident_id() != page
            || vm::ResolvedResidentPage::new(page, resolved.gpa_for_authority()) != Some(*resolved)
        {
            return Err(KernelStatus::StalePermit);
        }
        let prepared = self.prepare_initial_install(*resolved, address_space, record, view, gva)?;
        assert!(!prepared.requires_zero);
        Ok(prepared)
    }

    pub(crate) fn prepare_detached_ordinary_private_release<'proof, 'state>(
        &self,
        proof: &'proof OrdinaryPrivatePreserveReleased<'state>,
        teardown_key: ResidentTeardownKey,
        page: vm::ResidentPageId,
        index: u64,
    ) -> Result<PreparedOrdinaryPrivateReleaseRecycle<'proof, 'state>, KernelStatus> {
        let request = proof.request();
        let mapping = proof.mapping();
        let identity = proof.identity(index)?;
        let page_slot = page.slot_for_authority() as usize;
        let Some(ResidentPageSlot::Detached { fact }) = self.pages.get(page_slot) else {
            return Err(KernelStatus::StaleHandle);
        };
        let resolved = fact.resolved();
        let expected_gva = mapping
            .base
            .checked_add(
                index
                    .checked_mul(vm::PAGE_SIZE)
                    .ok_or(KernelStatus::StalePermit)?,
            )
            .ok_or(KernelStatus::StalePermit)?;
        let mut prior_attachments = (*fact).attachments_before_detach().into_iter().flatten();
        let exact_prior_attachment = prior_attachments.next().is_some_and(|attachment| {
            attachment.address_space == proof.owner().address_space()
                && attachment.mapping == mapping.id
                && attachment.gva == expected_gva
                && attachment.charge_owner == mapping.charge_owner
        }) && prior_attachments.next().is_none();
        if proof.owner().address_space() != teardown_key.address_space()
            || proof.page_count() != request.range.page_count
            || request.method != MemoryMethod::PreserveCommit
            || request.boot_generation != identity.boot_generation.raw()
            || request.object.slot != identity.object.slot
            || request.object.generation != identity.object.generation
            || request.mapping.id != mapping.id.raw()
            || request.range.base_page != 0
            || request.range.page_count == 0
            || index >= request.range.page_count
            || request.range.page_count.checked_mul(vm::PAGE_SIZE) != Some(mapping.size)
            || mapping.binding.object != identity.object
            || !Self::retained_private_shape(mapping)
            || mapping.binding.share != PageShareMode::Private
            || !mapping.read
            || !mapping.write
            || mapping.execute
            || mapping.content_sealed
            || fact.page() != page
            || page.generation_for_authority() == 0
            || fact.teardown_key() != teardown_key
            || fact.disposition() != ResidentDetachDispositionKind::RequiresScrub
            || fact.detached_attachment_count() != 1
            || fact.remaining_attachment_count() != 0
            || !exact_prior_attachment
            || fact.backing_operation() != request.operation_id
            || fact.hivebase_workspace() != request.workspace
            || fact.claims.object != mapping.binding.object
            || fact.claims.object_page_index != index
            || fact.claims.share != PageShareMode::Private
            || fact.claims.security_scope != mapping.binding.security_scope
            || fact.claims.security_class != mapping.binding.security_class
            || fact.claims.security_class != MemorySecurityClass::Ordinary
            || fact.claims.workspace != mapping.binding.workspace
            || fact.claims.source != ResidentPageSource::OwnedInitialized
            || !matches!(fact.origin,
                ResidentBackingOrigin::Anonymous { generation, lease_epoch }
                    if generation == identity.boot_generation && lease_epoch != 0)
            || resolved.resident_id() != page
            || vm::ResolvedResidentPage::new(page, resolved.gpa_for_authority()) != Some(resolved)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(PreparedOrdinaryPrivateReleaseRecycle {
            proof,
            page_slot,
            generation: page.generation_for_authority(),
            page,
            teardown_key,
            identity,
        })
    }

    /// Preserve Release already proved the backing gone. Keep the exact identity reserved and
    /// closing until the original terminal ACK lets MemoryControl finish the local slot.
    pub(crate) fn commit_detached_ordinary_private_release(
        &mut self,
        prepared: PreparedOrdinaryPrivateReleaseRecycle<'_, '_>,
    ) {
        let Some(ResidentPageSlot::Detached { fact }) = self.pages.get(prepared.page_slot) else {
            unreachable!("private D130 preflight fixed the detached slot");
        };
        assert_eq!(fact.page(), prepared.page);
        assert_eq!(fact.page().generation_for_authority(), prepared.generation);
        assert_eq!(fact.teardown_key(), prepared.teardown_key);
        assert_eq!(fact.backing_operation(), prepared.identity.operation_id);
        assert_eq!(fact.claims.object, prepared.identity.object);
        assert_eq!(fact.claims.object_page_index, prepared.identity.page_index);
        assert_eq!(fact.claims.source, ResidentPageSource::OwnedInitialized);
        assert_eq!(
            prepared.proof.identity(prepared.identity.page_index),
            Ok(prepared.identity)
        );
        assert!(matches!(fact.origin,
            ResidentBackingOrigin::Anonymous { generation, lease_epoch }
                if generation == prepared.identity.boot_generation && lease_epoch != 0));
        self.pages[prepared.page_slot] = ResidentPageSlot::AnonymousReserved {
            generation: prepared.generation,
            identity: prepared.identity,
            closing: true,
        };
    }

    #[cfg(test)]
    pub(crate) fn ordinary_private_backing_for_test(
        &self,
        page: vm::ResidentPageId,
    ) -> Option<(u64, u64)> {
        match self.pages.get(page.slot_for_authority() as usize)? {
            ResidentPageSlot::Live {
                generation,
                resolved,
                origin: ResidentBackingOrigin::Anonymous { lease_epoch, .. },
                ..
            } if *generation == page.generation_for_authority() => {
                Some((resolved.gpa_for_authority(), *lease_epoch))
            }
            _ => None,
        }
    }
    pub(crate) fn preflight_ordinary_private_backing(
        &self,
        page: OrdinaryPrivatePage,
        backing: WorkspaceResidentPage,
    ) -> Result<(), KernelStatus> {
        let identity = page.identity();
        let request = page.request();
        let mapping = page.mapping();
        if request.method != MemoryMethod::PreserveCommit
            || request.boot_generation != identity.boot_generation.raw()
            || request.object.slot != identity.object.slot
            || request.object.generation != identity.object.generation
            || request.mapping.id != mapping.id.raw()
            || request.range.base_page != 0
            || request.range.page_count != mapping.size / vm::PAGE_SIZE
            || page.index() >= request.range.page_count
            || !Self::retained_private_shape(mapping)
            || mapping.binding.share != PageShareMode::Private
            || !mapping.read
            || !mapping.write
            || mapping.execute
            || mapping.content_sealed
            || backing.lease_epoch == 0
            || vm::ResolvedResidentPage::new(page.page(), backing.guest_physical_address).is_none()
            || self.anonymous_reserved_page(identity)? != page.page()
        {
            return Err(KernelStatus::StalePermit);
        }
        if self.backing_address_is_owned(backing.guest_physical_address) {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(())
    }

    pub(crate) fn bind_ordinary_private_initialized(
        &mut self,
        receipt: &OrdinaryPrivateInitReceipt,
    ) -> Result<vm::ResolvedResidentPage, KernelStatus> {
        let intent = receipt.intent();
        if intent.sent().action() != WorkspaceMemoryAction::AcknowledgePrivatePage {
            return Err(KernelStatus::WrongState);
        }
        let page = intent.page();
        self.preflight_ordinary_private_backing(page, intent.backing())?;
        self.bind_initialized_private_backing(
            page.identity(),
            page.page(),
            page.request(),
            page.mapping(),
            intent.backing(),
        )
    }
}
