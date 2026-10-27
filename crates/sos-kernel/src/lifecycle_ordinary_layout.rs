//! Retained initial-layout preparation stays in the original AS, VM and RP arenas.
//! No per-page token array, second owner table or cross-call install capability.
use super::*;
use crate::memory_control::ordinary_private::OrdinaryInitialBacking;
use crate::objects::ObjectAuthority;
use shared::workspace_memory_gateway::{WorkspaceMemoryAction, WorkspaceMemoryPage};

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
    /// The checked Source receipt selects policy; neither Entry names nor MM's slot selectors
    /// can choose an ordinary principal. The original permit and live AS remain the owners.
    /// The original checked NORMAL support birth and its retained machine seed own this route.
    /// The service's Entry and public interface alone confer no peer authority.
    pub(crate) fn ordinary_local_workspace_peer_owner(
        &self, ledger: &crate::boot_generation_ledger::BootGenerationLedger,
        start: StartFact, endpoint: ObjectRef,
    ) -> Result<StartFact, KernelStatus> {
        if self.start_fact(start.process)? != start
            || !matches!(start.context.subject, ExecutionSubject::System { .. })
            || !matches!(start.issuer, PermitIssuer::Assembler { .. }) {
            return Err(KernelStatus::OperationDenied);
        }
        let (birth, _) = self.ordinary_live_namespace_birth(start.process, start.lifecycle_epoch)?
            .ok_or(KernelStatus::OperationDenied)?;
        let checked = birth.checked_target.ok_or(KernelStatus::OperationDenied)?;
        // The original checked plan may choose the Raw client slot. Prove its actual initial
        // capability, then rejoin the machine seed object below; no product names select authority.
        let table=self.handles(start.process)?;
        let original=(0..birth.plan.extra_count()).filter_map(|index|birth.plan.extra(index))
            .any(|slot|slot.kind==HandleType::Endpoint && slot.rights==shared::kernel_abi::ENDPOINT_RIGHT_INVOKE
                && table.initial_capability_at_slot(slot.slot,HandleType::Endpoint,crate::endpoint::ENDPOINT_INVOKE)
                    .is_ok_and(|cap|cap.object==endpoint && !cap.is_borrowed() && !cap.is_coordinator_pinned()));
        if !original {return Err(KernelStatus::OperationDenied);}
        let assembler = self.start_fact(birth.source_owner)?;
        let (root, _) = ledger.active_ready_root_runtime_facts(assembler)?;
        let local = ledger.runtime_local_source_identity()?.ok_or(KernelStatus::OperationDenied)?;
        if local.is_system() || root.root_index != shared::boot_policy::M1_NORMAL_ROOT_COUNT - 1
            || assembler.context.workspace != start.context.workspace {
            return Err(KernelStatus::OperationDenied);
        }
        let seeds = self.handles(assembler.process)?;
        let seed = seeds.initial_capability_at_slot(shared::system_boot::ASSEMBLER_NORMAL_SUPPORT_RAW_SLOT,
            HandleType::Endpoint, crate::endpoint::ENDPOINT_INVOKE)?;
        let issuer = seeds.initial_capability_at_slot(shared::system_boot::ASSEMBLER_NORMAL_SUPPORT_ISSUER_SLOT,
            HandleType::LaunchAuthority, Rights::NONE)?;
        if seed.object != endpoint || self.system_launch_checked_source(issuer.object)? != Some(checked.0) {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(assembler)
    }

    pub(crate) fn ordinary_bulk_window_policy(
        &self, ledger: &crate::boot_generation_ledger::BootGenerationLedger,
        start: StartFact, key: shared::kernel_abi::BulkBufferProfileKey, now:Deadline,
    ) -> Result<shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile, KernelStatus> {
        if self.start_fact(start.process)? != start
            || !matches!(start.context.subject, ExecutionSubject::System { .. } | ExecutionSubject::User { .. })
            || !matches!(start.issuer, PermitIssuer::Assembler { .. })
        { return Err(KernelStatus::OperationDenied); }
        let (birth, _) = self.ordinary_live_namespace_birth(start.process, start.lifecycle_epoch)?
            .ok_or(KernelStatus::OperationDenied)?;
        let (source, instance) = birth.checked_target.ok_or(KernelStatus::OperationDenied)?;
        let profile = if matches!(start.context.subject,ExecutionSubject::User{..}) {
            if !((birth.plan.entry_contract_id()==shared::shell_entry::ENTRY_ID && matches!(key.raw(),1|2))
                || (birth.plan.entry_contract_id()==shared::file_actions::ENTRY_ID && key.raw()==1)
                || (birth.plan.entry_contract_id()==shared::environment_actions::ENTRY_ID && key.raw()==2))
                || birth.plan.deadline().clock_epoch!=now.clock_epoch || birth.plan.deadline().ticks<=now.ticks {
                return Err(KernelStatus::OperationDenied);
            }
            let index=self.locate_address_space(start.address_space)?;
            let AddressSpaceSlot::Live{layout,..}=self.address_spaces[index] else{return Err(KernelStatus::StalePermit);};
            if initial_layout_seal_digest(&layout.seal)!=start.initial_layout_seal_digest {return Err(KernelStatus::StalePermit);}
            let window=layout.seal.ordinary_bulk_windows.iter().copied().flatten().find(|window|window.profile_key==key)
                .ok_or(KernelStatus::OperationDenied)?;
            shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile{
                source_object_id:source,instance,profile_key:key,
                backing:shared::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage{member:window.owner_member,offset:window.owner_offset},
                page_count:1,endpoint_client_slot:key.raw() as u32+5,
                mode:shared::boot_policy::MachineBulkBufferMode::WriteTransferred,
                security_class:shared::memory_security::MemorySecurityClass::Ordinary,
                operation_budget:1,deadline_window_ticks:birth.plan.deadline().ticks-now.ticks,
            }
        } else { ledger.runtime_ordinary_bulk_window_policy(source, instance, key)? };
        let slot = (0..birth.plan.extra_count()).filter_map(|index| birth.plan.extra(index))
            .find(|slot| slot.slot == profile.endpoint_client_slot)
            .ok_or(KernelStatus::OperationDenied)?;
        if slot.kind != HandleType::Endpoint
            || slot.rights != shared::kernel_abi::ENDPOINT_RIGHT_INVOKE
        { return Err(KernelStatus::OperationDenied); }
        Ok(profile)
    }

    pub(crate) fn ordinary_memory_policy(
        &self, ledger: &crate::boot_generation_ledger::BootGenerationLedger, start: StartFact,
    ) -> Result<shared::boot_policy::MachineOrdinaryMemoryPolicyProfile, KernelStatus> {
        if self.start_fact(start.process)? != start
            || !matches!(start.context.subject, ExecutionSubject::System { .. })
            || !matches!(start.issuer, PermitIssuer::Assembler { .. })
        { return Err(KernelStatus::OperationDenied); }
        let (birth, _) = self.ordinary_live_namespace_birth(start.process, start.lifecycle_epoch)?
            .ok_or(KernelStatus::OperationDenied)?;
        let (source, instance) = birth.checked_target.ok_or(KernelStatus::OperationDenied)?;
        ledger.runtime_ordinary_memory_policy(source, instance)
    }

    /// Resolve only the exact private page retained in this live ordinary initial seal.
    pub(crate) fn resolve_ordinary_owned_bulk_window(
        &self, start: StartFact,
        profile: shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile,
        mm: ObjectRef, pages: &mut [Option<vm::ResidentPageId>],
    ) -> Result<MappingRecord, KernelStatus> {
        pages.fill(None);
        let shared::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage { member, offset } = profile.backing
            else { return Err(KernelStatus::OperationDenied); };
        if self.start_fact(start.process)? != start || profile.page_count as usize > pages.len() {
            return Err(KernelStatus::StalePermit);
        }
        let slot = self.locate_address_space(start.address_space)?;
        let AddressSpaceSlot::Live { generation, root, layout, process, .. } = self.address_spaces[slot]
            else { return Err(KernelStatus::StalePermit); };
        if generation != start.address_space.generation || process != start.process
            || initial_layout_seal_digest(&layout.seal) != start.initial_layout_seal_digest
            || !matches!(layout.seal.pager, InitialPagerMode::ServicePager(pager) if pager.pager == mm)
        { return Err(KernelStatus::StalePermit); }
        let projected = layout.seal.ordinary_bulk_windows.iter().copied().flatten()
            .find(|window| window.profile_key == profile.profile_key).ok_or(KernelStatus::OperationDenied)?;
        if projected.profile_key != profile.profile_key
            || projected.owner_member != member
            || projected.owner_offset != offset
        { return Err(KernelStatus::OperationDenied); }
        let record = layout.mappings.iter().copied().flatten()
            .find(|record| record.id == projected.mapping).ok_or(KernelStatus::StalePermit)?;
        if record.generation != layout.seal.layout_generation
            || record.binding.kind != MappingObjectKind::Anonymous
            || record.binding.share != PageShareMode::Private
            || record.binding.security_class != profile.security_class
            || record.binding.workspace != start.context.workspace.workspace
            || record.charge_owner.subject != start.context.subject
            || record.charge_owner.package_instance != start.context.package_instance
            || record.charge_owner.workspace != start.context.workspace.workspace
            || !record.read || !record.write || record.execute || record.content_sealed
            || record.population != MappingPopulation::FullyMapped
            || record.guard_low_size != 0 || record.guard_high_size != 0
            || record.size != u64::from(profile.page_count) * vm::PAGE_SIZE
        { return Err(KernelStatus::StalePermit); }
        for (index, output) in pages.iter_mut().take(profile.page_count as usize).enumerate() {
            let (permissions, resident) = self.vm.query_user_resident(root,
                record.base + index as u64 * vm::PAGE_SIZE).map_err(vm_status)?
                .ok_or(KernelStatus::StalePermit)?;
            if permissions != (vm::PagePerms { read: true, write: true, execute: false }) {
                return Err(KernelStatus::StalePermit);
            }
            *output = Some(resident);
        }
        Ok(record)
    }

    pub(crate) fn preflight_ordinary_start_prepare_call(
        &self, lease: &OrdinaryCreatorLease, active: ActiveMemoryControlFact,
        assembler: ObjectRef, authority: RawHandle, words: &[u64], now: Deadline,
    ) -> Result<(), KernelStatus> {
        if !lease.is_address_space_owned() || lease.is_closing() {
            return Err(KernelStatus::WrongState);
        }
        let parsed = parse_start_prepare_words(words)?;
        let identity = self.preflight_ordinary_creator(active, assembler, authority,
            parsed.launch_operation, Some((parsed.assembly_revision, parsed.package_instance)), now)?;
        if identity != lease.identity { return Err(KernelStatus::StalePermit); }
        self.validate_ordinary_creator_custody(lease)
    }

    /// Mechanical cancellation drains any AS handle issued by SealLayout before
    /// freeing its generation. This also covers a lost Seal reply and MM death;
    /// no provider-local raw selector or live Process phase is required.
    pub(crate) fn close_ordinary_creator_mm_handle<O: ObjectAccess>(
        &mut self, mm: ObjectRef, object: ObjectRef, objects: &mut O,
    ) -> Result<(), KernelStatus> {
        if object.kind != HandleType::AddressSpace { return Err(KernelStatus::WrongHandleType); }
        let process_slot = self.locate_process(mm)?;
        let table = self.publication.handles_mut(process_slot);
        if let Some((handle, capability)) = table.unique_occupied_handle_for_object(object)? {
            if capability.is_borrowed() || capability.is_coordinator_pinned()
                || capability.grant.bounds.rights != Rights::NONE
                || capability.grant.bounds.operation_budget_ceiling != 0
                || capability.grant.bounds.delegation_depth != 0
            { return Err(KernelStatus::StalePermit); }
            objects.preflight_final_reference_release(object, 1)?;
            table.close(handle, objects)?;
        }
        Ok(())
    }

    /// Derive the seal from actual prepared records, or from its exact sealed replay.
    /// Neither a caller digest nor a caller-selected mapping identity is accepted.
    pub(crate) fn ordinary_creating_seal_candidate<
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &self,
        lease: &OrdinaryCreatorLease,
        objects: &ObjectAuthority<B, BYTES, D, DA>,
        input: shared::memory_control_ordinary::MemoryControlOrdinarySealLayoutRequest,
        pager: crate::fault::PagerBinding,
    ) -> Result<InitialLayoutSeal, KernelStatus> {
        self.validate_ordinary_creator_custody(lease)?;
        input.validate()?;
        let mut records = [None; MAX_LAYOUT_MAPPINGS];
        let generation = match &self.address_spaces[lease.address_space.slot as usize] {
            AddressSpaceSlot::Building {
                layout_generation,
                initial_reservations,
                ..
            } => {
                for (index, reservation) in initial_reservations.iter().enumerate() {
                    match reservation {
                        InitialMappingReservation::Vacant
                            if lease.initial_backings[index].is_none() => {}
                        InitialMappingReservation::RetainedPrepared { record, .. }
                            if lease.initial_backings[index].is_some() =>
                        {
                            records[index] = Some(*record)
                        }
                        _ => return Err(KernelStatus::WrongState),
                    }
                }
                *layout_generation
            }
            AddressSpaceSlot::InitialLayoutSealed { layout, .. } => {
                records = layout.mappings;
                layout.seal.layout_generation
            }
            _ => return Err(KernelStatus::WrongState),
        };
        let mapping_for_slot = |slot: usize| -> Result<MappingId, KernelStatus> {
            let id = match lease.initial_backings.get(slot) {
                Some(Some(OrdinaryInitialBacking::Output(binding))) => {
                    objects
                        .ordinary_output_creation(binding.id)?
                        .virtual_reservation
                        .mapping
                        .id
                }
                Some(Some(OrdinaryInitialBacking::Private(state))) => state.record().id.raw(),
                _ => return Err(KernelStatus::InvalidDescriptor),
            };
            records
                .iter()
                .flatten()
                .find(|record| record.id.raw() == id)
                .map(|record| record.id)
                .ok_or(KernelStatus::StalePermit)
        };
        let mut bulk_windows = [None; shared::memory_control_ordinary::MAX_ORDINARY_INITIAL_BULK_WINDOWS];
        for (output, window) in bulk_windows.iter_mut().zip(input.bulk_windows) {
            *output = window.map(|window| {
                Ok(OrdinaryBulkWindowProjection { profile_key: window.profile_key,
                    mapping: mapping_for_slot(window.slot as usize)?,
                    owner_member: window.owner_member, owner_offset: window.owner_offset })
            }).transpose()?;
        }
        Ok(InitialLayoutSeal {
            generation: input.seal_generation,
            launch_operation: lease.identity.launch,
            assembly_revision: lease.identity.assembly,
            mapping_set_digest: layout_mapping_digest(&records),
            pager: InitialPagerMode::ServicePager(pager),
            startup_abi_revision: input.abi_revision as u16,
            startup_mapping: Some(mapping_for_slot(input.startup_slot as usize)?),
            startup_data_offset: input.startup_offset,
            startup_data_bytes: input.startup_bytes,
            env_mapping: input
                .environment_slot
                .map(|slot| mapping_for_slot(slot as usize))
                .transpose()?,
            boot_import_window: None,
            layout_window_start: input.window_start,
            layout_window_end: input.window_end,
            layout_generation: generation,
            entropy_quality: input.entropy_quality as u32,
            ordinary_bulk_windows: bulk_windows,
        })
    }

    /// Capacity is checked before the first PTE. A sealed replay returns the one
    /// existing MM-owned handle; it never creates an alias or a second reference.
    pub(crate) fn preflight_ordinary_sealed_handle(
        &self,
        lease: &OrdinaryCreatorLease,
        mm: ObjectRef,
    ) -> Result<Option<(RawHandle, InitialLayoutSeal)>, KernelStatus> {
        self.validate_ordinary_creator_custody(lease)?;
        if lease.identity.mm != mm
            || self.start_fact(mm)?.lifecycle_epoch != lease.identity.mm_epoch
        {
            return Err(KernelStatus::StalePermit);
        }
        let table = self.process_handle_table(mm)?;
        let found = table.unique_occupied_handle_for_object(lease.address_space_object())?;
        match self.address_spaces[lease.address_space.slot as usize] {
            AddressSpaceSlot::Building { .. } => {
                if found.is_some() {
                    return Err(KernelStatus::StalePermit);
                }
                if table.available() == 0 {
                    return Err(KernelStatus::HandleTableFull);
                }
                Ok(None)
            }
            AddressSpaceSlot::InitialLayoutSealed { layout, .. } => {
                let (handle, cap) = found.ok_or(KernelStatus::StalePermit)?;
                if cap.is_borrowed() {
                    return Err(KernelStatus::OperationDenied);
                }
                Ok(Some((handle, layout.seal)))
            }
            _ => Err(KernelStatus::WrongState),
        }
    }

    /// The same aggregate gate retained the preflighted table slot and immutable LA.
    pub(crate) fn commit_ordinary_sealed_handle(
        &mut self,
        lease: &OrdinaryCreatorLease,
        mm: ObjectRef,
        object: ObjectRef,
        replay: Option<RawHandle>,
    ) -> RawHandle {
        assert_eq!(object, lease.address_space_object());
        if let Some(handle) = replay {
            return handle;
        }
        let authority = self
            .locate_launch_authority(lease.identity.authority)
            .expect("same preflighted LA");
        let LaunchAuthoritySlot::Occupied { scope, .. } = self.authorities[authority] else {
            unreachable!("same preflighted LA")
        };
        let grant = GrantCeiling::new(
            GrantBounds::new(
                Rights::NONE,
                Deadline::new(scope.deadline.ticks, scope.deadline.clock_epoch),
                0,
                0,
            ),
            RevocationStamp::new(0, 0),
        );
        self.live_handles(mm)
            .expect("same current MM table")
            .issue(object, grant)
            .expect("table capacity preflighted before first PTE")
    }

    fn retained_mapping(
        &self,
        lease: &OrdinaryCreatorLease,
        index: usize,
    ) -> Result<(MappingRecord, u32, u32), KernelStatus> {
        self.validate_ordinary_creator_custody(lease)?;
        let Some(AddressSpaceSlot::Building {
            root,
            layout_generation,
            initial_reservations,
            ..
        }) = self.address_spaces.get(lease.address_space.slot as usize)
        else {
            return Err(KernelStatus::WrongState);
        };
        let Some(InitialMappingReservation::RetainedPrepared {
            record,
            expected_pages,
            prepared_pages,
            committed_pages: 0,
        }) = initial_reservations.get(index)
        else {
            return Err(KernelStatus::WrongState);
        };
        if record.generation != *layout_generation
            || !lease.identity.matches_charge(record.charge_owner)
            || *prepared_pages > *expected_pages
            || self.vm.root_gpa(*root).is_err()
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok((*record, *expected_pages, *prepared_pages))
    }

    fn retain_mapping(&mut self, prepared: PreparedInitialMapping) {
        let AddressSpaceSlot::Building {
            generation,
            root,
            initial_reservations,
            ..
        } = &mut self.address_spaces[prepared.address_space.slot as usize]
        else {
            unreachable!("same Building AS");
        };
        assert_eq!(*generation, prepared.address_space.generation);
        assert_eq!(*root, prepared.root);
        let InitialMappingReservation::Prepared {
            record,
            expected_pages,
            prepared_pages,
            committed_pages: 0,
        } = initial_reservations[prepared.canonical_slot]
        else {
            unreachable!("original short mapping token");
        };
        assert_eq!(record, prepared.record);
        assert_eq!(expected_pages, prepared.expected_pages);
        initial_reservations[prepared.canonical_slot] =
            InitialMappingReservation::RetainedPrepared {
                record,
                expected_pages,
                prepared_pages,
                committed_pages: 0,
            };
    }

    fn resume_mapping(
        &mut self,
        lease: &OrdinaryCreatorLease,
        index: usize,
    ) -> Result<PreparedInitialMapping, KernelStatus> {
        let (record, expected_pages, prepared_pages) = self.retained_mapping(lease, index)?;
        let AddressSpaceSlot::Building {
            root,
            initial_reservations,
            ..
        } = &mut self.address_spaces[lease.address_space.slot as usize]
        else {
            unreachable!();
        };
        let (initial_start, _) = initial_mapped_range(&record)?;
        initial_reservations[index] = InitialMappingReservation::Prepared {
            record,
            expected_pages,
            prepared_pages,
            committed_pages: 0,
        };
        Ok(PreparedInitialMapping {
            address_space: lease.address_space,
            root: *root,
            canonical_slot: index,
            record,
            initial_start,
            expected_pages,
        })
    }

    fn ordinary_layout_root(
        &self,
        lease: &OrdinaryCreatorLease,
    ) -> Result<vm::TableRef, KernelStatus> {
        self.validate_ordinary_creator_custody(lease)?;
        let AddressSpaceSlot::Building { root, mappings, .. } =
            &self.address_spaces[lease.address_space.slot as usize]
        else {
            return Err(KernelStatus::WrongState);
        };
        if mappings.iter().any(Option::is_some) || lease.initial_stack.is_some() {
            return Err(KernelStatus::WrongState);
        }
        Ok(*root)
    }
    pub(crate) fn ordinary_initial_layout_prepared_set(
        &self,
        lease: &OrdinaryCreatorLease,
    ) -> Result<(), KernelStatus> {
        self.ordinary_layout_root(lease)?;
        let AddressSpaceSlot::Building {
            initial_reservations,
            ..
        } = &self.address_spaces[lease.address_space.slot as usize]
        else {
            unreachable!();
        };
        for (slot, backing) in lease.initial_backings.iter().enumerate() {
            match (backing, initial_reservations[slot]) {
                (None, InitialMappingReservation::Vacant) => {}
                (
                    Some(_),
                    InitialMappingReservation::Prepared { .. }
                    | InitialMappingReservation::RetainedPrepared { .. },
                ) => {}
                _ => return Err(KernelStatus::WrongState),
            }
        }
        Ok(())
    }

    fn initial_layout_record<
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &self,
        lease: &OrdinaryCreatorLease,
        objects: &ObjectAuthority<B, BYTES, D, DA>,
        owner: OrdinaryInitialViewOwner,
        slot: usize,
        base: u64,
        complete: bool,
    ) -> Result<MappingRecord, KernelStatus> {
        match lease.initial_backings.get(slot).and_then(Option::as_ref) {
            Some(OrdinaryInitialBacking::Output(binding)) => {
                let creation = objects.ordinary_output_creation(binding.id)?;
                if creation.owner != owner {
                    return Err(KernelStatus::StalePermit);
                }
                if complete {
                    let _ = objects.sealed_ordinary_output_page(binding.id, owner, 0)?;
                } else {
                    objects.preflight_ordinary_output_closing(binding.id, owner)?;
                }
                self.ordinary_output_record(lease, creation, binding.security_scope, base)
            }
            Some(OrdinaryInitialBacking::Private(state)) => state.ready_record(owner, base),
            None => Err(KernelStatus::StalePermit),
        }
    }

    fn inspect_initial_layout_page<
        const RP: usize,
        const RA: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &self,
        lease: &OrdinaryCreatorLease,
        resident: &ResidentPageAuthority<RP, RA>,
        objects: &ObjectAuthority<B, BYTES, D, DA>,
        owner: OrdinaryInitialViewOwner,
        slot: usize,
        record: MappingRecord,
        view: KernelMappingView,
        index: u64,
        gva: u64,
        commitment: Option<&[u8; 32]>,
    ) -> Result<vm::ResolvedResidentPage, KernelStatus> {
        match lease.initial_backings.get(slot).and_then(Option::as_ref) {
            Some(OrdinaryInitialBacking::Output(binding)) => resident
                .inspect_retained_output_install(
                    binding.id,
                    objects.ordinary_output_creation(binding.id)?,
                    index,
                    commitment.ok_or(KernelStatus::StalePermit)?,
                    record,
                    view,
                    gva,
                ),
            Some(OrdinaryInitialBacking::Private(state)) => resident
                .inspect_retained_private_install(
                    &state.ready_window(owner, record.base)?,
                    index,
                    record,
                    view,
                    gva,
                ),
            None => Err(KernelStatus::StalePermit),
        }
    }
}

impl MemoryControlAuthority {
    /// Prepare the complete canonical initial records and one complete unpublished view set.
    /// Actual checked-plan placement supplies these bases at the creating joint.
    pub(crate) fn prepare_retained_ordinary_initial_layout<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        fault: &mut FaultDispatchAuthority<FT, FA, FV>,
        objects: &ObjectAuthority<B, BYTES, D, DA>,
        active: ActiveMemoryControlFact,
        key: u64,
        placements: &[(usize, u64)],
        pager: crate::fault::PagerBinding,
        now: Deadline,
    ) -> Result<(), KernelStatus> {
        self.rechecked_retained_ordinary_creator_inputs(lifecycle, active, key, now)?;
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        let root = lifecycle.ordinary_layout_root(lease)?;
        let owner = lifecycle.ordinary_initial_view_owner(lease, key)?;
        if placements.is_empty()
            || placements.len() != lease.initial_backings.iter().flatten().count()
            || !pager.is_well_formed()
            || pager.address_space != lease.address_space
            || pager.pager != active.start().process
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut records = [None; MAX_LAYOUT_MAPPINGS];
        for &(slot, base) in placements {
            if slot >= MAX_LAYOUT_MAPPINGS || records[slot].is_some() {
                return Err(KernelStatus::InvalidDescriptor);
            }
            records[slot] =
                Some(lifecycle.initial_layout_record(lease, objects, owner, slot, base, true)?);
        }
        let AddressSpaceSlot::Building {
            initial_reservations,
            ..
        } = &lifecycle.address_spaces[lease.address_space.slot as usize]
        else {
            unreachable!();
        };
        let custody = fault.ordinary_creator_views_custody(owner)?;
        if initial_reservations
            .iter()
            .any(|v| !matches!(v, InitialMappingReservation::Vacant))
        {
            for slot in 0..MAX_LAYOUT_MAPPINGS {
                match records[slot] {
                    Some(record) if lifecycle.retained_mapping(lease, slot)?.0 == record => {}
                    None if matches!(
                        initial_reservations[slot],
                        InitialMappingReservation::Vacant
                    ) => {}
                    _ => return Err(KernelStatus::StalePermit),
                }
            }
            let fact =
                fault.preflight_initial_views_rollback(lease.address_space, &custody, None)?;
            if fact.pager_mode != Some(InitialPagerMode::ServicePager(pager))
                || fact.count as usize != placements.len()
            {
                return Err(KernelStatus::StalePermit);
            }
            for record in records.iter().flatten() {
                if !fault
                    .initial_views_custody_view(&custody, record.id)?
                    .matches_record(*record)
                {
                    return Err(KernelStatus::StalePermit);
                }
            }
            return Ok(());
        }
        if !matches!(custody, InitialViewsCustody::Vacant)
            || lifecycle
                .vm
                .first_4k_leaf(root)
                .map_err(vm_status)?
                .is_some()
        {
            return Err(KernelStatus::WrongState);
        }
        let mut slots: [Option<PreparedMappingSlot>; MAX_LAYOUT_MAPPINGS] =
            core::array::from_fn(|_| None);
        let result = (|| {
            for (index, record) in records.iter().enumerate() {
                if let Some(record) = record {
                    let token = lifecycle
                        .reserve_initial_mapping_slot(lease.address_space_object(), index)?;
                    slots[index] = Some(token);
                    lifecycle.preflight_initial_mapping_record_with_planned(
                        slots[index].as_ref().unwrap(),
                        *record,
                        records[..index].iter().flatten(),
                    )?;
                }
            }
            let seed = KernelMappingView::from_initial_record(
                *records
                    .iter()
                    .flatten()
                    .next()
                    .expect("nonempty exact placements"),
                MappingViewState::Active,
            );
            let mut views = [seed; MAX_LAYOUT_MAPPINGS];
            let mut count = 0;
            for record in records.iter().flatten() {
                let view =
                    KernelMappingView::from_initial_record(*record, MappingViewState::Active);
                // Namespace IDs follow creation order, not canonical layout slots.
                // The original fault view contract requires increasing MappingId.
                let mut at = count;
                while at > 0 && views[at - 1].mapping.raw() > view.mapping.raw() {
                    views[at] = views[at - 1];
                    at -= 1;
                }
                views[at] = view;
                count += 1;
            }
            fault.prepare_initial_views(
                lease.address_space,
                InitialPagerMode::ServicePager(pager),
                &views[..count],
            )
        })();
        let views = match result {
            Ok(v) => v,
            Err(status) => {
                for token in slots.into_iter().rev().flatten() {
                    lifecycle.abort_initial_mapping_slot(token);
                }
                return Err(status);
            }
        };
        for (slot, record) in records.into_iter().enumerate() {
            if let Some(record) = record {
                let token =
                    lifecycle.commit_initial_mapping_record(slots[slot].take().unwrap(), record);
                lifecycle.retain_mapping(token);
            }
        }
        let views = fault.commit_initial_views(views);
        fault
            .retain_ordinary_initial_views(views, owner)
            .unwrap_or_else(|_| unreachable!("same original creator/view gate"));
        Ok(())
    }

    /// Prepare exactly the next canonical page, or verify its original retained
    /// replay. No PTE is published, including after a later page fails.
    pub(crate) fn prepare_retained_ordinary_initial_layout_page<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        fault: &FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
        objects: &ObjectAuthority<B, BYTES, D, DA>,
        active: ActiveMemoryControlFact,
        key: u64,
        slot: usize,
        page_index: u64,
        now: Deadline,
    ) -> Result<(), KernelStatus> {
        self.rechecked_retained_ordinary_creator_inputs(lifecycle, active, key, now)?;
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        let (record, expected, prepared) = lifecycle.retained_mapping(lease, slot)?;
        if page_index >= u64::from(expected) || page_index > u64::from(prepared) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let owner = lifecycle.ordinary_initial_view_owner(lease, key)?;
        let custody = fault.retained_ordinary_initial_views(owner)?;
        let view = fault.initial_views_custody_view(&custody, record.id)?;
        let (initial_start, _) = initial_mapped_range(&record)?;
        let gva = initial_start + page_index * vm::PAGE_SIZE;
        let binding = lease.ordinary_output(slot);
        let commitment = binding
            .map(|binding| {
                WorkspaceMemoryPage::request(
                    WorkspaceMemoryAction::Prepare,
                    objects.ordinary_output_creation(binding.id)?.residency,
                )
                .map(|page| page.message_digest())
                .map_err(|_| KernelStatus::InvalidDescriptor)
            })
            .transpose()?;
        if page_index < u64::from(prepared) {
            let page = lifecycle.inspect_initial_layout_page(
                lease,
                resident,
                objects,
                owner,
                slot,
                record,
                view,
                page_index,
                gva,
                commitment.as_ref(),
            )?;
            let mut seen = false;
            lifecycle
                .vm
                .for_each_retained_resident_leaf(
                    lifecycle.ordinary_layout_root(lease)?,
                    &mut |va, held| {
                        if va == gva {
                            if held != page.resident_id() {
                                return Err(vm::VmError::LeafOwnerMismatch);
                            }
                            seen = true;
                        }
                        Ok(())
                    },
                )
                .map_err(vm_status)?;
            return if seen {
                Ok(())
            } else {
                Err(KernelStatus::StalePermit)
            };
        }
        let mapping = lifecycle.resume_mapping(lease, slot)?;
        let result = (|| {
            lifecycle.preflight_initial_mapping_page(&mapping, gva)?;
            if let Some(binding) = binding {
                let sealed = objects.sealed_ordinary_output_page(binding.id, owner, page_index)?;
                let target = self.ordinary_output_page_target(lifecycle, active, key, slot, now)?;
                let page = resident.promote_ordinary_output_page(&sealed, &target)?;
                let leaf = lifecycle
                    .vm
                    .reserve_resident_leaf(
                        mapping.root,
                        gva,
                        page.resident_id(),
                        mapping_page_perms(&record),
                    )
                    .map_err(vm_status)?;
                let target = match self.ordinary_output_mapping_target(
                    lifecycle, fault, active, key, slot, &mapping, gva, now,
                ) {
                    Ok(v) => v,
                    Err(status) => {
                        lifecycle.vm.abort_leaf_reservation(leaf);
                        return Err(status);
                    }
                };
                let install = match resident.prepare_ordinary_output_install(&sealed, &target) {
                    Ok(v) => v,
                    Err(status) => {
                        lifecycle.vm.abort_leaf_reservation(leaf);
                        return Err(status);
                    }
                };
                resident.retain_initial_install(install);
                lifecycle.vm.retain_resident_leaf(leaf);
            } else {
                let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
                let Some(OrdinaryInitialBacking::Private(state)) =
                    lease.initial_backings[slot].as_ref()
                else {
                    return Err(KernelStatus::StalePermit);
                };
                let window = state.ready_window(owner, record.base)?;
                let install = resident.prepare_private_initial_install(
                    &window,
                    page_index,
                    lease.address_space,
                    record,
                    view,
                    gva,
                )?;
                let page = install.resolved();
                let leaf = match lifecycle.vm.reserve_resident_leaf(
                    mapping.root,
                    gva,
                    page.resident_id(),
                    mapping_page_perms(&record),
                ) {
                    Ok(v) => v,
                    Err(status) => {
                        resident.abort_fault_install(install);
                        return Err(vm_status(status));
                    }
                };
                resident.retain_initial_install(install);
                lifecycle.vm.retain_resident_leaf(leaf);
            }
            lifecycle.commit_initial_mapping_page_prepared(&mapping, gva);
            Ok(())
        })();
        lifecycle.retain_mapping(mapping);
        result
    }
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
    /// Verify both complete original arenas, not just the pages the caller lists.
    /// `complete` selects full commit versus mechanical prefix abort; it is never
    /// exposed as a caller-provided initialization or closure proof.
    fn preflight_retained_initial_layout<
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &self,
        lease: &OrdinaryCreatorLease,
        key: u64,
        fault: &FaultDispatchAuthority<FT, FA, FV>,
        resident: &ResidentPageAuthority<RP, RA>,
        objects: &ObjectAuthority<B, BYTES, D, DA>,
        complete: bool,
    ) -> Result<(vm::TableRef, OrdinaryInitialViewOwner), KernelStatus> {
        let root = self.ordinary_layout_root(lease)?;
        let owner = self.ordinary_initial_view_owner(lease, key)?;
        let custody = fault.retained_ordinary_initial_views(owner)?;
        let fact = fault.preflight_initial_views_rollback(lease.address_space, &custody, None)?;
        let Some(InitialPagerMode::ServicePager(pager)) = fact.pager_mode else {
            return Err(KernelStatus::StalePermit);
        };
        if pager.address_space != lease.address_space || pager.pager != lease.identity.mm {
            return Err(KernelStatus::StalePermit);
        }
        let mut commitments = [None; MAX_LAYOUT_MAPPINGS];
        let mut total = 0u32;
        let mut mappings = 0u32;
        let AddressSpaceSlot::Building {
            initial_reservations,
            ..
        } = &self.address_spaces[lease.address_space.slot as usize]
        else {
            unreachable!();
        };
        for slot in 0..MAX_LAYOUT_MAPPINGS {
            if lease.initial_backings[slot].is_none() {
                if !matches!(
                    initial_reservations[slot],
                    InitialMappingReservation::Vacant
                ) {
                    return Err(KernelStatus::StalePermit);
                }
                continue;
            }
            let (record, expected, prepared) = self.retained_mapping(lease, slot)?;
            if complete && expected != prepared {
                return Err(KernelStatus::WouldBlock);
            }
            if self.initial_layout_record(lease, objects, owner, slot, record.base, complete)?
                != record
            {
                return Err(KernelStatus::StalePermit);
            }
            if !fault
                .initial_views_custody_view(&custody, record.id)?
                .matches_record(record)
            {
                return Err(KernelStatus::StalePermit);
            }
            if let Some(binding) = lease.ordinary_output(slot) {
                commitments[slot] = Some(
                    WorkspaceMemoryPage::request(
                        WorkspaceMemoryAction::Prepare,
                        objects.ordinary_output_creation(binding.id)?.residency,
                    )
                    .map_err(|_| KernelStatus::InvalidDescriptor)?
                    .message_digest(),
                );
            }
            total = total
                .checked_add(prepared)
                .ok_or(KernelStatus::ResourceExhausted)?;
            mappings += 1;
        }
        if mappings == 0
            || fact.count != mappings
            || usize::try_from(total).ok().is_none_or(|n| n > RP)
        {
            return Err(KernelStatus::OperationDenied);
        }
        let mut rejection = None;
        let count = self
            .vm
            .for_each_retained_resident_leaf(root, &mut |gva, page| {
                let result = (|| {
                    let mut found = None;
                    for slot in 0..MAX_LAYOUT_MAPPINGS {
                        if lease.initial_backings[slot].is_none() {
                            continue;
                        }
                        let (record, _, prepared) = self.retained_mapping(lease, slot)?;
                        let (initial_start, initial_end) = initial_mapped_range(&record)?;
                        if gva < initial_start || gva >= initial_end {
                            continue;
                        }
                        if found.is_some() {
                            return Err(KernelStatus::OperationDenied);
                        }
                        let index = (gva - initial_start) / vm::PAGE_SIZE;
                        if index >= u64::from(prepared) {
                            return Err(KernelStatus::OperationDenied);
                        }
                        let view = fault.initial_views_custody_view(&custody, record.id)?;
                        let resolved = self.inspect_initial_layout_page(
                            lease,
                            resident,
                            objects,
                            owner,
                            slot,
                            record,
                            view,
                            index,
                            gva,
                            commitments[slot].as_ref(),
                        )?;
                        if resolved.resident_id() != page {
                            return Err(KernelStatus::StalePermit);
                        }
                        found = Some(());
                    }
                    found.ok_or(KernelStatus::OperationDenied)
                })();
                if let Err(status) = result {
                    rejection = Some(status);
                    return Err(vm::VmError::LeafOwnerMismatch);
                }
                Ok(())
            })
            .map_err(|status| rejection.unwrap_or_else(|| vm_status(status)))?;
        if count != total || resident.retained_initial_install_count(lease.address_space)? != total
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok((root, owner))
    }
}

impl MemoryControlAuthority {
    /// All fallible work, including the complete VM/RP closure, precedes the first
    /// PTE. Afterwards restore short tokens from the original journals and commit
    /// with assertions only. No page-count-sized scratch is allocated.
    #[cfg(test)]
    pub(crate) fn commit_retained_ordinary_initial_layout<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        fault: &FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
        objects: &ObjectAuthority<B, BYTES, D, DA>,
        active: ActiveMemoryControlFact,
        key: u64,
        now: Deadline,
    ) -> Result<(), KernelStatus> {
        self.commit_retained_ordinary_initial_layout_inner(
            lifecycle, fault, resident, objects, active, key, None, now,
        )
    }

    pub(crate) fn seal_retained_ordinary_initial_layout<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        fault: &FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
        objects: &ObjectAuthority<B, BYTES, D, DA>,
        active: ActiveMemoryControlFact,
        key: u64,
        seal: InitialLayoutSeal,
        now: Deadline,
    ) -> Result<ObjectRef, KernelStatus> {
        let space = self
            .retained_ordinary_creator_lease_mut(active, key)?
            .address_space_object();
        self.commit_retained_ordinary_initial_layout_inner(
            lifecycle,
            fault,
            resident,
            objects,
            active,
            key,
            Some(seal),
            now,
        )?;
        Ok(space)
    }

    fn commit_retained_ordinary_initial_layout_inner<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        fault: &FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
        objects: &ObjectAuthority<B, BYTES, D, DA>,
        active: ActiveMemoryControlFact,
        key: u64,
        seal: Option<InitialLayoutSeal>,
        now: Deadline,
    ) -> Result<(), KernelStatus> {
        self.rechecked_retained_ordinary_creator_inputs(lifecycle, active, key, now)?;
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        let (root, owner) = lifecycle
            .preflight_retained_initial_layout(lease, key, fault, resident, objects, true)?;
        let custody = fault
            .retained_ordinary_initial_views(owner)
            .expect("whole layout preflight fixed original views");
        if let Some(seal) = seal {
            let mut records = [None; MAX_LAYOUT_MAPPINGS];
            for (slot, backing) in lease.initial_backings.iter().enumerate() {
                if backing.is_some() {
                    records[slot] = Some(lifecycle.retained_mapping(lease, slot)?.0);
                }
            }
            lifecycle.validate_initial_layout_candidate(
                lease.address_space_object(),
                seal,
                &records,
            )?;
            let fact =
                fault.preflight_initial_views_rollback(lease.address_space, &custody, None)?;
            if fact.pager_mode != Some(seal.pager) {
                return Err(KernelStatus::StalePermit);
            }
        }
        // Infallible half: no Result propagation, transport, allocation or clock read.
        for slot in 0..MAX_LAYOUT_MAPPINGS {
            if lease.initial_backings[slot].is_none() {
                continue;
            }
            let mapping = lifecycle
                .resume_mapping(lease, slot)
                .expect("original retained mapping was preflighted");
            let record = mapping.record;
            let digest = lease.ordinary_output(slot).map(|binding| {
                WorkspaceMemoryPage::request(
                    WorkspaceMemoryAction::Prepare,
                    objects
                        .ordinary_output_creation(binding.id)
                        .expect("same original owner")
                        .residency,
                )
                .expect("canonical original request")
                .message_digest()
            });
            let view = fault
                .initial_views_custody_view(&custody, record.id)
                .expect("same retained view");
            for index in 0..u64::from(mapping.expected_pages) {
                let gva = mapping.initial_start + index * vm::PAGE_SIZE;
                let page = lifecycle
                    .inspect_initial_layout_page(
                        lease,
                        resident,
                        objects,
                        owner,
                        slot,
                        record,
                        view,
                        index,
                        gva,
                        digest.as_ref(),
                    )
                    .expect("exact original retained RP was preflighted");
                let attachment = crate::fault::ResidentAttachment {
                    address_space: lease.address_space,
                    mapping: record.id,
                    mapping_epoch: view.epoch,
                    gva,
                    charge_owner: record.charge_owner,
                };
                let install = resident
                    .resume_retained_initial_install(page.resident_id(), attachment)
                    .expect("same original pending attachment");
                let leaf = lifecycle
                    .vm
                    .prepare_retained_resident_leaf(
                        root,
                        gva,
                        page.resident_id(),
                        mapping_page_perms(&record),
                    )
                    .expect("same retained leaf/path; no allocation");
                let map = lifecycle
                    .vm
                    .bind_resolved_page(leaf, page)
                    .unwrap_or_else(|_| unreachable!("same resolved backing"));
                resident.commit_fault_install(install);
                lifecycle.vm.commit_prepared_map(map);
                lifecycle.commit_initial_mapping_page_live(&mapping, gva);
            }
            lifecycle.finish_initial_mapping(mapping);
        }
        if let Some(seal) = seal {
            let slot = lease.address_space.slot as usize;
            let AddressSpaceSlot::Building {
                creator,
                generation,
                asid,
                root: held_root,
                mappings,
                initial_reservations,
                ..
            } = lifecycle.address_spaces[slot]
            else {
                unreachable!("same preflighted Building AS");
            };
            assert_eq!(generation, lease.address_space.generation);
            assert_eq!(held_root, root);
            assert!(initial_reservations
                .iter()
                .all(|item| matches!(item, InitialMappingReservation::Vacant)));
            lifecycle.address_spaces[slot] = AddressSpaceSlot::InitialLayoutSealed {
                creator,
                generation,
                asid,
                root,
                layout: SealedLayout {
                    seal,
                    mappings,
                    boot_import_window_open: false,
                },
            };
        }
        Ok(())
    }

    /// Mechanical cancellation uses original custody even after LA/MM admission
    /// expires. Preflight the entire retained prefix before releasing any token.
    pub(crate) fn abort_retained_ordinary_initial_layout<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        fault: &mut FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
        objects: &mut ObjectAuthority<B, BYTES, D, DA>,
        active: ActiveMemoryControlFact,
        key: u64,
    ) -> Result<(), KernelStatus> {
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        let Some(AddressSpaceSlot::Building {
            initial_reservations,
            ..
        }) = lifecycle
            .address_spaces
            .get(lease.address_space.slot as usize)
        else {
            return Ok(());
        };
        if !initial_reservations
            .iter()
            .any(|v| matches!(v, InitialMappingReservation::RetainedPrepared { .. }))
        {
            return Ok(());
        }
        self.mark_retained_ordinary_creator_closing(active, key)?;
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        let owner = lifecycle.ordinary_initial_view_owner(lease, key)?;
        for (_, binding) in lease.ordinary_outputs() {
            objects.close_ordinary_output(binding.id, owner)?;
        }
        let (root, owner) = lifecycle
            .preflight_retained_initial_layout(lease, key, fault, resident, objects, false)?;
        let custody = fault
            .retained_ordinary_initial_views(owner)
            .expect("same original views");
        for slot in (0..MAX_LAYOUT_MAPPINGS).rev() {
            if lease.initial_backings[slot].is_none() {
                continue;
            }
            let (_, _, prepared) = lifecycle
                .retained_mapping(lease, slot)
                .expect("whole prefix preflighted");
            let mapping = lifecycle
                .resume_mapping(lease, slot)
                .expect("same original mapping");
            let record = mapping.record;
            let digest = lease.ordinary_output(slot).map(|binding| {
                WorkspaceMemoryPage::request(
                    WorkspaceMemoryAction::Prepare,
                    objects
                        .ordinary_output_creation(binding.id)
                        .expect("same original owner")
                        .residency,
                )
                .expect("canonical original request")
                .message_digest()
            });
            let view = fault
                .initial_views_custody_view(&custody, record.id)
                .expect("same retained view");
            for index in (0..u64::from(prepared)).rev() {
                let gva = mapping.initial_start + index * vm::PAGE_SIZE;
                let page = lifecycle
                    .inspect_initial_layout_page(
                        lease,
                        resident,
                        objects,
                        owner,
                        slot,
                        record,
                        view,
                        index,
                        gva,
                        digest.as_ref(),
                    )
                    .expect("exact retained prefix RP");
                let attachment = crate::fault::ResidentAttachment {
                    address_space: lease.address_space,
                    mapping: record.id,
                    mapping_epoch: view.epoch,
                    gva,
                    charge_owner: record.charge_owner,
                };
                let install = resident
                    .resume_retained_initial_install(page.resident_id(), attachment)
                    .expect("same pending attachment");
                resident.abort_fault_install(install);
                lifecycle
                    .vm
                    .release_retained_resident_leaf(root, gva, page.resident_id())
                    .expect("same retained empty leaf");
                lifecycle.abort_initial_mapping_page_prepared(&mapping, gva);
            }
            lifecycle.abort_prepared_initial_mapping(mapping);
        }
        fault.abort_retained_ordinary_initial_views(owner);
        Ok(())
    }
}
