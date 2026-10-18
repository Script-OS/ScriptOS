//! Same-slot sealed output provenance. Promotion grants no generic resident handle,
//! PTE, Source, DMA or Bulk authority. The original object owns the only requests.
use super::*;
use crate::memory_control::ordinary_output::{
    OrdinaryOutputMappingTarget, OrdinaryOutputPageTarget,
};
use crate::objects::{
    OrdinaryOutputCreation, OrdinaryOutputId, ReleasedOrdinaryOutput, SealedOrdinaryOutputPage,
};
use shared::workspace_memory_gateway::{
    MemoryOperationRequest, MemoryOperationState, WorkspaceMemoryAction, WorkspaceMemoryPage,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OrdinaryOutputResidentOrigin {
    output: OrdinaryOutputId,
    generation: BootGenerationId,
    lease_epoch: u64,
    request_commitment: [u8; 32],
}
impl OrdinaryOutputResidentOrigin {
    pub(super) fn generation(self) -> BootGenerationId {
        self.generation
    }
    pub(super) fn hash_into(self, hash: &mut blake3::Hasher) {
        hash.update(&self.output.slot.to_le_bytes());
        hash.update(&self.output.generation.to_le_bytes());
        hash.update(&self.generation.raw().to_le_bytes());
        hash.update(&self.lease_epoch.to_le_bytes());
        hash.update(&self.request_commitment);
    }
    pub(super) fn matches_commitment(self, generation: u64, commitment: &[u8; 32]) -> bool {
        self.generation.raw() == generation && self.request_commitment == *commitment
    }
}

/// Transient same-gate commit plan. The borrowed proof came from the original
/// CacheObject's actual Released custody; no scrub receipt or new journal is minted.
pub(crate) struct PreparedOutputCacheClosure<'a> {
    page_slot: usize,
    page: vm::ResidentPageId,
    key: ResidentTeardownKey,
    proof: &'a ReleasedOrdinaryOutput<'a>,
    page_index: u64,
}

impl<const P: usize, const A: usize> ResidentPageAuthority<P, A> {
    /// Consume the short typed token into this very page's original mutation
    /// lane. The matching zero-PTE leaf remains in VM's original retained ledger.
    pub(crate) fn retain_initial_install(&mut self, prepared: PreparedResidentInstall) {
        let ResidentPageSlot::Live {
            generation,
            authorization_epoch,
            claims,
            origin,
            mutation,
            private_owner,
            attachments,
            ..
        } = &mut self.pages[prepared.page_slot]
        else {
            unreachable!("typed install retains its original live slot");
        };
        assert_eq!(*generation, prepared.generation);
        assert_eq!(*authorization_epoch, prepared.authorization_epoch);
        assert_eq!(*claims, prepared.claims);
        match (origin, claims.source) {
            (ResidentBackingOrigin::OrdinaryOutput(_), ResidentPageSource::VerifiedImmutable) => {
                assert_eq!(*private_owner, Some(prepared.attachment.address_space))
            }
            (ResidentBackingOrigin::Anonymous { .. }, ResidentPageSource::OwnedInitialized) => {
                assert!(
                    private_owner.is_none_or(|owner| owner == prepared.attachment.address_space)
                );
                *private_owner = Some(prepared.attachment.address_space);
            }
            _ => unreachable!("only typed immutable Output and initialized Private use this lane"),
        }
        assert_eq!(*mutation, ResidentLocalMutation::InstallPrepared);
        assert!(attachments.iter().all(Option::is_none));
        assert!(!prepared.requires_zero);
        *mutation = ResidentLocalMutation::RetainedInitialInstall(prepared.attachment);
    }

    pub(crate) fn inspect_retained_output_install(
        &self,
        id: OrdinaryOutputId,
        creation: OrdinaryOutputCreation,
        page_index: u64,
        commitment: &[u8; 32],
        record: MappingRecord,
        view: KernelMappingView,
        gva: u64,
    ) -> Result<vm::ResolvedResidentPage, KernelStatus> {
        let request = creation.residency;
        if !view.matches_record(record)
            || view.state != MappingViewState::Active
            || record.binding.kind != MappingObjectKind::OrdinaryOutput
            || record.id.raw() != request.mapping.id
            || record.binding.object.slot != request.object.slot
            || record.binding.object.generation != request.object.generation
            || record.size != creation.byte_length
            || gva < record.base
            || gva % vm::PAGE_SIZE != 0
            || record
                .base
                .checked_add(record.size)
                .is_none_or(|end| gva >= end)
            || page_index != (gva - record.base) / vm::PAGE_SIZE
        {
            return Err(KernelStatus::StalePermit);
        }
        let expected = ResidentAttachment {
            address_space: creation.owner.address_space(),
            mapping: record.id,
            mapping_epoch: view.epoch,
            gva,
            charge_owner: record.charge_owner,
        };
        for slot in &self.pages {
            let ResidentPageSlot::Live {
                claims,
                origin: ResidentBackingOrigin::OrdinaryOutput(origin),
                resolved,
                backing_operation,
                hivebase_workspace,
                seal_epoch,
                mutation,
                private_owner,
                attachments,
                dma_pin_prepared,
                dma_pin,
                bulk_custody,
                ..
            } = slot
            else {
                continue;
            };
            if origin.output != id || claims.object_page_index != page_index {
                continue;
            }
            if !origin.matches_commitment(request.boot_generation, commitment)
                || *backing_operation != request.operation_id
                || *hivebase_workspace != request.workspace
                || origin.lease_epoch == 0
                || *seal_epoch != origin.lease_epoch
                || claims.object != record.binding.object
                || claims.share != record.binding.share
                || claims.security_scope != record.binding.security_scope
                || claims.security_class != record.binding.security_class
                || claims.workspace != record.binding.workspace
                || claims.source != ResidentPageSource::VerifiedImmutable
                || *private_owner != Some(expected.address_space)
                || *mutation != ResidentLocalMutation::RetainedInitialInstall(expected)
                || attachments.iter().any(Option::is_some)
                || dma_pin_prepared.is_some()
                || dma_pin.is_some()
                || bulk_custody.is_some()
            {
                return Err(KernelStatus::StalePermit);
            }
            return Ok(*resolved);
        }
        Err(KernelStatus::StaleHandle)
    }

    /// Restore only a previously retained exact attachment. This does not mint
    /// authority for another AS/GVA or advance the authorization epoch.
    pub(crate) fn resume_retained_initial_install(
        &mut self,
        page: vm::ResidentPageId,
        attachment: ResidentAttachment,
    ) -> Result<PreparedResidentInstall, KernelStatus> {
        let page_slot = page.slot_for_authority() as usize;
        let Some(ResidentPageSlot::Live {
            generation,
            authorization_epoch,
            claims,
            resolved,
            mutation,
            attachments,
            ..
        }) = self.pages.get_mut(page_slot)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if *generation != page.generation_for_authority()
            || *authorization_epoch == u32::MAX
            || *mutation != ResidentLocalMutation::RetainedInitialInstall(attachment)
            || attachments.iter().any(Option::is_some)
        {
            return Err(KernelStatus::StalePermit);
        }
        let attachment_index = attachments
            .iter()
            .position(Option::is_none)
            .ok_or(KernelStatus::ResourceExhausted)?;
        let prepared = PreparedResidentInstall {
            page_slot,
            generation: *generation,
            authorization_epoch: *authorization_epoch,
            claims: *claims,
            attachment_index,
            attachment,
            resolved: *resolved,
            requires_zero: false,
        };
        *mutation = ResidentLocalMutation::InstallPrepared;
        Ok(prepared)
    }

    pub(crate) fn retained_initial_install_count(
        &self,
        space: AddressSpaceId,
    ) -> Result<u32, KernelStatus> {
        let mut count = 0u32;
        for slot in &self.pages {
            if matches!(slot, ResidentPageSlot::Live {
                mutation: ResidentLocalMutation::RetainedInitialInstall(attachment), .. }
                if attachment.address_space == space)
            {
                count = count
                    .checked_add(1)
                    .ok_or(KernelStatus::ResourceExhausted)?;
            }
        }
        Ok(count)
    }

    /// Consume genuine original owner + canonical Prepared mapping/view witnesses.
    /// The common claims/MAC/epoch gate still owns the only attachment reservation.
    /// No generic install handle, cross-AS borrow or alias is returned.
    pub(crate) fn prepare_ordinary_output_install(
        &mut self,
        sealed: &SealedOrdinaryOutputPage<'_>,
        target: &OrdinaryOutputMappingTarget<'_>,
    ) -> Result<PreparedResidentInstall, KernelStatus> {
        let creator = target.target();
        let creation = sealed.creation();
        let record = target.record();
        let request = creation.residency;
        let execute = match request.method {
            shared::workspace_memory_gateway::MemoryMethod::CacheResident { execute } => execute,
            _ => return Err(KernelStatus::OperationDenied),
        };
        if sealed.id() != creator.output()
            || creation.owner != creator.owner()
            || request.boot_generation != creator.generation().raw()
            || request.logical_workspace_id != creator.workspace().workspace.raw()
            || request.logical_workspace_generation != creator.workspace().generation
            || record.id.raw() != request.mapping.id
            || record.binding.object.slot != request.object.slot
            || record.binding.object.generation != request.object.generation
            || record.binding.kind != MappingObjectKind::OrdinaryOutput
            || record.binding.object_page_base != 0
            || record.binding.share != PageShareMode::ReadBorrowed
            || record.binding.security_scope != creator.security_scope()
            || record.binding.security_class != MemorySecurityClass::Ordinary
            || record.binding.workspace != creator.workspace().workspace
            || record.size != creation.byte_length
            || !record.read
            || record.write
            || record.execute != execute
            || !record.content_sealed
            || record.population != crate::lifecycle::MappingPopulation::FullyMapped
            || record.guard_low_size != 0
            || record.guard_high_size != 0
            || sealed.page_index() != (target.gva() - record.base) / vm::PAGE_SIZE
        {
            return Err(KernelStatus::StalePermit);
        }
        let commitment = WorkspaceMemoryPage::request(WorkspaceMemoryAction::Prepare, request)
            .map_err(|_| KernelStatus::InvalidDescriptor)?
            .message_digest();
        let (page, resolved) = self
            .pages
            .iter()
            .enumerate()
            .find_map(|(index, slot)| match slot {
                ResidentPageSlot::Live {
                    generation,
                    resolved,
                    origin: ResidentBackingOrigin::OrdinaryOutput(origin),
                    claims,
                    private_owner,
                    attachments,
                    ..
                } if claims.object_page_index == sealed.page_index()
                    && origin.output == sealed.id()
                    && origin.matches_commitment(request.boot_generation, &commitment)
                    && *private_owner == Some(creator.owner().address_space())
                    && attachments.iter().all(Option::is_none) =>
                {
                    Some((
                        vm::ResidentPageId::new(index as u32, *generation)?,
                        *resolved,
                    ))
                }
                _ => None,
            })
            .ok_or(KernelStatus::OperationDenied)?;
        let handle = self.current_install_handle(page)?;
        let view = target.view();
        let prepared = self.preflight_resident_install_claims(ResidentInstallRequest {
            address_space: creator.owner().address_space(),
            mapping: record.id,
            mapping_epoch: view.epoch,
            fault_page_gva: target.gva(),
            object_page_index: sealed.page_index(),
            final_permissions: view.max_perms,
            materialization: PageMaterialization::ExistingResident,
            resident: handle,
            expected_object: record.binding.object,
            expected_object_kind: MappingObjectKind::OrdinaryOutput,
            expected_share: record.binding.share,
            expected_security_class: record.binding.security_class,
            expected_security_scope: record.binding.security_scope,
            expected_workspace: record.binding.workspace,
            charge_owner: record.charge_owner,
        })?;
        if prepared.resolved() != resolved {
            return Err(KernelStatus::StalePermit);
        }
        self.reserve_resident_install(&prepared);
        Ok(prepared)
    }

    /// Join the genuine sealed owner and current creator witness. Keep the exact
    /// cache page generation/GPA; neither a second registration nor a copy occurs.
    pub(crate) fn promote_ordinary_output_page(
        &mut self,
        sealed: &SealedOrdinaryOutputPage<'_>,
        target: &OrdinaryOutputPageTarget<'_>,
    ) -> Result<vm::ResolvedResidentPage, KernelStatus> {
        let creation = sealed.creation();
        let request = creation.residency;
        let page_index = sealed.page_index();
        if sealed.id() != target.output()
            || creation.owner != target.owner()
            || request.boot_generation != target.generation().raw()
            || request.logical_workspace_id != target.workspace().workspace.raw()
            || request.logical_workspace_generation != target.workspace().generation
        {
            return Err(KernelStatus::StalePermit);
        }
        let commitment = WorkspaceMemoryPage::request(WorkspaceMemoryAction::Prepare, request)
            .map_err(|_| KernelStatus::InvalidDescriptor)?
            .message_digest();
        let claims = ResidentPageClaims {
            object: MemoryObjectId::new(request.object.slot, request.object.generation)
                .ok_or(KernelStatus::InvalidDescriptor)?,
            object_page_index: page_index,
            share: PageShareMode::ReadBorrowed,
            security_class: MemorySecurityClass::Ordinary,
            security_scope: target.security_scope(),
            workspace: target.workspace().workspace,
            source: ResidentPageSource::VerifiedImmutable,
        };
        // Exact promotion replay is effect-free and never mints a generic handle.
        for slot in &self.pages {
            if let ResidentPageSlot::Live {
                origin: ResidentBackingOrigin::OrdinaryOutput(origin),
                claims: held,
                private_owner,
                resolved,
                mutation,
                ..
            } = slot
            {
                if held.object_page_index == page_index
                    && origin.output == sealed.id()
                    && origin.matches_commitment(request.boot_generation, &commitment)
                {
                    if *held != claims || *private_owner != Some(creation.owner.address_space()) {
                        return Err(KernelStatus::StalePermit);
                    }
                    if *mutation != ResidentLocalMutation::Idle {
                        return Err(KernelStatus::WouldBlock);
                    }
                    return Ok(*resolved);
                }
            }
        }
        let page = self.cache_page(request, page_index)?;
        let slot = page.slot_for_authority() as usize;
        let ResidentPageSlot::CacheBacked {
            generation,
            request: held,
            page_index: found,
            resolved,
            lease_epoch,
            state: MemoryOperationState::Sealed,
            content:
                cache::CachePageContent::Written {
                    bytes: 4096,
                    digest,
                },
        } = self.pages[slot]
        else {
            return Err(KernelStatus::WrongState);
        };
        if held != request
            || found != page_index
            || generation != page.generation_for_authority()
            || lease_epoch == 0
        {
            return Err(KernelStatus::StalePermit);
        }
        self.pages[slot] = ResidentPageSlot::Live {
            generation,
            authorization_epoch: 1,
            claims,
            resolved,
            backing_operation: request.operation_id,
            hivebase_workspace: request.workspace,
            origin: ResidentBackingOrigin::OrdinaryOutput(OrdinaryOutputResidentOrigin {
                output: sealed.id(),
                generation: target.generation(),
                lease_epoch,
                request_commitment: commitment,
            }),
            content_operation: request.operation_id,
            content_digest: digest,
            // This origin's epoch is the actual sealed cache backing lease. It is
            // not a Package Source observation or a Boot content seal receipt.
            seal_epoch: lease_epoch,
            mutation: ResidentLocalMutation::Idle,
            dma_pin_prepared: None,
            dma_pin: None,
            bulk_custody: None,
            private_owner: Some(creation.owner.address_space()),
            attachments: [None; A],
        };
        Ok(resolved)
    }

    pub(super) fn is_ordinary_output_page(&self, page: vm::ResidentPageId) -> bool {
        matches!(self.pages.get(page.slot_for_authority() as usize),
            Some(ResidentPageSlot::Live { generation,
                origin: ResidentBackingOrigin::OrdinaryOutput(_), .. })
                if *generation == page.generation_for_authority())
    }

    pub(crate) fn detached_ordinary_output_id(
        &self,
        key: ResidentTeardownKey,
        page: vm::ResidentPageId,
    ) -> Result<Option<OrdinaryOutputId>, KernelStatus> {
        let fact = self.detached_fact(key, page)?;
        Ok(match fact.origin {
            ResidentBackingOrigin::OrdinaryOutput(origin) => Some(origin.output),
            _ => None,
        })
    }

    /// Closing an uninstalled promoted output can return to the original cache
    /// lane. Validate every page before the first mutation. Attached pages must
    /// use the later exact D130 detach/release path, never this rollback.
    pub(crate) fn return_unattached_output_cache(
        &mut self,
        id: OrdinaryOutputId,
        creation: OrdinaryOutputCreation,
    ) -> Result<bool, KernelStatus> {
        let request = creation.residency;
        let commitment = WorkspaceMemoryPage::request(WorkspaceMemoryAction::Prepare, request)
            .map_err(|_| KernelStatus::InvalidDescriptor)?
            .message_digest();
        for slot in &self.pages {
            if let ResidentPageSlot::Detached { fact } = slot {
                if let ResidentBackingOrigin::OrdinaryOutput(origin) = fact.origin {
                    if origin.output == id {
                        self.validate_detached_output(fact, id, creation, &commitment)?;
                    }
                }
            }
            if let ResidentPageSlot::Live {
                origin: ResidentBackingOrigin::OrdinaryOutput(origin),
                claims,
                private_owner,
                attachments,
                mutation,
                dma_pin_prepared,
                dma_pin,
                bulk_custody,
                ..
            } = slot
            {
                if origin.output != id {
                    continue;
                }
                if !origin.matches_commitment(request.boot_generation, &commitment)
                    || claims.object.slot != request.object.slot
                    || claims.object.generation != request.object.generation
                    || claims.object_page_index >= request.range.page_count
                    || *private_owner != Some(creation.owner.address_space())
                {
                    return Err(KernelStatus::StalePermit);
                }
                if *mutation != ResidentLocalMutation::Idle
                    || dma_pin_prepared.is_some()
                    || dma_pin.is_some()
                    || bulk_custody.is_some()
                    || attachments.iter().any(Option::is_some)
                {
                    return Err(KernelStatus::WouldBlock);
                }
            }
        }
        let mut changed = false;
        for slot in &mut self.pages {
            if let ResidentPageSlot::Live {
                generation,
                resolved,
                claims,
                content_digest,
                origin: ResidentBackingOrigin::OrdinaryOutput(origin),
                ..
            } = *slot
            {
                if origin.output != id {
                    continue;
                }
                changed = true;
                *slot = ResidentPageSlot::CacheBacked {
                    generation,
                    request,
                    page_index: claims.object_page_index,
                    resolved,
                    lease_epoch: origin.lease_epoch,
                    state: MemoryOperationState::Sealed,
                    content: cache::CachePageContent::Written {
                        bytes: 4096,
                        digest: content_digest,
                    },
                };
            }
        }
        Ok(changed)
    }

    fn validate_detached_output(
        &self,
        fact: &ResidentDetachFact<A>,
        id: OrdinaryOutputId,
        creation: OrdinaryOutputCreation,
        commitment: &[u8; 32],
    ) -> Result<(), KernelStatus> {
        let request = creation.residency;
        let ResidentBackingOrigin::OrdinaryOutput(origin) = fact.origin else {
            return Err(KernelStatus::OperationDenied);
        };
        if origin.output != id
            || !origin.matches_commitment(request.boot_generation, commitment)
            || origin.lease_epoch == 0
            || fact.teardown_key.address_space() != creation.owner.address_space()
            || fact.disposition != ResidentDetachDispositionKind::RequiresScrub
            || fact.remaining_attachment_count != 0
            || fact.detached_attachment_count == 0
            || fact.backing_operation != request.operation_id
            || fact.content_operation != request.operation_id
            || fact.hivebase_workspace != request.workspace
            || fact.seal_epoch != origin.lease_epoch
            || fact.claims.object.slot != request.object.slot
            || fact.claims.object.generation != request.object.generation
            || fact.claims.object_page_index >= request.range.page_count
            || fact.claims.share != PageShareMode::ReadBorrowed
            || fact.claims.source != ResidentPageSource::VerifiedImmutable
            || fact.claims.security_class != MemorySecurityClass::Ordinary
            || fact.claims.workspace.raw() != request.logical_workspace_id
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    pub(crate) fn prepare_detached_output_cache_closure<'a>(
        &self,
        key: ResidentTeardownKey,
        page: vm::ResidentPageId,
        proof: &'a ReleasedOrdinaryOutput<'a>,
    ) -> Result<PreparedOutputCacheClosure<'a>, KernelStatus> {
        let page_slot = page.slot_for_authority() as usize;
        let Some(ResidentPageSlot::Detached { fact }) = self.pages.get(page_slot) else {
            return Err(KernelStatus::StaleHandle);
        };
        let request = proof.creation().residency;
        let commitment = WorkspaceMemoryPage::request(WorkspaceMemoryAction::Prepare, request)
            .map_err(|_| KernelStatus::InvalidDescriptor)?
            .message_digest();
        self.validate_detached_output(fact, proof.id(), proof.creation(), &commitment)?;
        if fact.page != page || fact.teardown_key != key {
            return Err(KernelStatus::StalePermit);
        }
        Ok(PreparedOutputCacheClosure {
            page_slot,
            page,
            key,
            proof,
            page_index: fact.claims.object_page_index,
        })
    }

    /// Keep the original generation and cache identity until the original HS ACK.
    /// Lifecycle commits this together with the sole D130 progress cursor/counts.
    pub(crate) fn commit_detached_output_cache_closure(
        &mut self,
        prepared: PreparedOutputCacheClosure<'_>,
    ) {
        let ResidentPageSlot::Detached { fact } = &self.pages[prepared.page_slot] else {
            unreachable!("typed Output preflight fixed the original detached slot");
        };
        assert_eq!(fact.page, prepared.page);
        assert_eq!(fact.teardown_key, prepared.key);
        assert_eq!(fact.claims.object_page_index, prepared.page_index);
        self.pages[prepared.page_slot] = ResidentPageSlot::CacheClosed {
            generation: prepared.page.generation_for_authority(),
            request: prepared.proof.creation().residency,
            page_index: prepared.page_index,
        };
    }
}
