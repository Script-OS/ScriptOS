//! Creator-owned private image records and bounded current-MM staging access.
use super::*;
use crate::memory_control::ordinary_private::{OrdinaryPrivateKind, OrdinaryPrivateSpec};
use shared::workspace_memory_gateway::{MemoryMethod, MemoryOperationRequest};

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
    pub(crate) fn ordinary_private_record(
        &self,
        lease: &OrdinaryCreatorLease,
        spec: OrdinaryPrivateSpec,
        request: MemoryOperationRequest,
        security_scope: SecurityScopeId,
    ) -> Result<MappingRecord, KernelStatus> {
        self.validate_ordinary_creator_custody(lease)?;
        spec.validate()?;
        let AddressSpaceSlot::Building {
            layout_generation, ..
        } = self.address_spaces[lease.address_space.slot as usize]
        else {
            return Err(KernelStatus::WrongState);
        };
        let (kind, population, guard_low_pages, guard_high_pages) = match spec.kind {
            OrdinaryPrivateKind::PrivateImage | OrdinaryPrivateKind::ZeroedPrivate => (
                MappingObjectKind::Anonymous,
                MappingPopulation::FullyMapped,
                0,
                0,
            ),
            OrdinaryPrivateKind::Stack {
                guard_low_pages,
                guard_high_pages,
            } => (
                MappingObjectKind::Stack,
                MappingPopulation::DownwardStack {
                    committed_size: spec.pages * vm::PAGE_SIZE,
                },
                guard_low_pages,
                guard_high_pages,
            ),
        };
        if request.method
            != (MemoryMethod::VirtualReserve {
                guard_low_pages,
                guard_high_pages,
            })
            || request.range.base_page != 0
            || request.range.page_count != spec.pages
        {
            return Err(KernelStatus::StalePermit);
        }
        let target = lease.identity.target();
        let record = MappingRecord {
            id: MappingId::new(request.mapping.id).ok_or(KernelStatus::InvalidDescriptor)?,
            generation: layout_generation,
            binding: MappingObjectBinding {
                object: MemoryObjectId::new(request.object.slot, request.object.generation)
                    .ok_or(KernelStatus::InvalidDescriptor)?,
                object_page_base: 0,
                kind,
                share: PageShareMode::Private,
                security_scope,
                workspace: target.workspace.workspace,
                security_class: MemorySecurityClass::Ordinary,
            },
            charge_owner: ChargeOwner {
                subject: target.subject,
                workspace: target.workspace.workspace,
                package_instance: target.package_instance,
            },
            read: true,
            write: true,
            execute: false,
            content_sealed: false,
            base: spec.base,
            size: spec.pages * vm::PAGE_SIZE,
            population,
            alignment: vm::PAGE_SIZE,
            guard_low_size: guard_low_pages * vm::PAGE_SIZE,
            guard_high_size: guard_high_pages * vm::PAGE_SIZE,
        };
        validate_new_mapping_record(
            &record,
            layout_generation,
            lease
                .initial_backings
                .iter()
                .flatten()
                .filter_map(|backing| match backing {
                    crate::memory_control::ordinary_private::OrdinaryInitialBacking::Private(
                        state,
                    ) => Some(state.record()),
                    crate::memory_control::ordinary_private::OrdinaryInitialBacking::Output(_) => {
                        None
                    }
                }),
        )?;
        Ok(record)
    }

    /// HS owns the private extent, but only this original Building AS can prove
    /// that no VS PTE has exposed the page being initialized.
    pub(crate) fn preflight_ordinary_private_unpublished(
        &self,
        owner: OrdinaryInitialViewOwner,
        record: MappingRecord,
    ) -> Result<(), KernelStatus> {
        let Some(AddressSpaceSlot::Building {
            generation,
            creator: Some(creator),
            root,
            layout_generation,
            mappings,
            ..
        }) = self.address_spaces.get(owner.address_space.slot as usize)
        else {
            return Err(KernelStatus::WrongState);
        };
        let typed_population = match (record.binding.kind, record.population) {
            (MappingObjectKind::Anonymous, MappingPopulation::FullyMapped) => {
                record.guard_low_size == 0 && record.guard_high_size == 0
            }
            (MappingObjectKind::Stack, MappingPopulation::DownwardStack { committed_size }) => {
                committed_size == record.size
                    && record.guard_low_size >= vm::PAGE_SIZE
                    && record.guard_high_size >= vm::PAGE_SIZE
            }
            _ => false,
        };
        if *generation != owner.address_space.generation
            || creator.digest() != owner.identity_digest
            || *layout_generation != owner.layout_generation
            || record.generation != *layout_generation
            || !creator.matches_charge(record.charge_owner)
            || !typed_population
            || record.binding.share != PageShareMode::Private
            || !record.read
            || !record.write
            || record.execute
            || record.content_sealed
            || mappings.iter().any(Option::is_some)
            || self.vm.first_4k_leaf(*root).map_err(vm_status)?.is_some()
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(())
    }

    pub(crate) fn ordinary_private_has_vm_leaf(&self, page: vm::ResidentPageId) -> bool {
        self.vm.has_resident_leaf(page)
    }

    pub(crate) fn preflight_current_ordinary_staging_owner(
        &self,
        expected: StartFact,
    ) -> Result<(), KernelStatus> {
        let (_, fact, _, _, _) = self.current_user_address_space()?;
        if fact != expected {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(())
    }

    /// Ordinary staging is a current MM-owned private RW/NX mapping. A generic
    /// readable permit (for example a provider Bulk mapping) is insufficient.
    pub(crate) fn prepare_current_ordinary_staging_read(
        &self,
        va: u64,
        bytes: usize,
    ) -> Result<CurrentUserRangePermit<'_>, KernelStatus> {
        if bytes > PROCESS_CONTROL_BUFFER_MAX_BYTES as usize {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let permit = self.prepare_bounded_current_user_range(
            va,
            bytes,
            CurrentUserAccess::Read,
            Some(MemorySecurityClass::Ordinary),
        )?;
        let (_, _, _, layout, _) = self.current_user_address_space()?;
        for page in permit.pages.iter().flatten() {
            let record = layout
                .mappings
                .iter()
                .flatten()
                .find(|record| record.id == page.mapping)
                .ok_or(KernelStatus::InvalidUserBuffer)?;
            if record.binding.share != PageShareMode::Private || !record.write || record.execute {
                return Err(KernelStatus::InvalidUserBuffer);
            }
        }
        Ok(permit)
    }
}
