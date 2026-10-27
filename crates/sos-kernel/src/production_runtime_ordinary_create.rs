//! Actual current-MM creating calls. All lasting state remains in the original
//! creator, CacheObject, resident, VM and view owners; this module retains none.
use super::*;
use crate::memory_control::{
    ordinary_output::OrdinaryOutputSpec,
    ordinary_private::{OrdinaryInitialBacking, OrdinaryPrivateKind, OrdinaryPrivateSpec},
    ActiveMemoryControlFact,
};
use shared::memory_control_ordinary::{
    MemoryControlOrdinaryDescriptor as Creating, MemoryControlOrdinaryWindowKind as Kind,
};

impl<PUB> ProductionRuntimeAuthority<PUB>
where
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    /// A descriptor is decoded once from the immutable Snapshot. The same gate
    /// excludes changes to its Buffer/capability through every stopped-HS exchange.
    /// This narrow recheck deliberately borrows no ObjectAuthority or boot aggregate:
    /// Output Provision holds disjoint mutable cache/mailbox fields while calling it.
    #[cfg(target_arch = "riscv64")]
    unsafe fn recheck_ordinary_creating_effect(
        target: *mut Self,
        request: CapInvokeRequest,
        descriptor: crate::capability::Capability,
        active: ActiveMemoryControlFact,
        key: u64,
    ) -> Result<(Deadline, crate::fault::PagerBinding), KernelStatus> {
        let now = Self::formal_boot_now(target)?;
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let control = &*core::ptr::addr_of!((*target).memory_control);
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        lifecycle.preflight_current_ordinary_staging_owner(active.start())?;
        control.recheck_ordinary_creating_call(
            lifecycle.start_fact(active.start().process)?,
            lifecycle.process_handle_table(active.start().process)?,
            request,
            descriptor,
            active,
            now,
        )?;
        ledger.validate_active_memory_control(active)?;
        let endpoints = EndpointAuthority::new(
            &mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).waits),
        );
        let pager = crate::boot_runtime::authorize_ready_ordinary_pager_binding(
            ledger, lifecycle, control, &endpoints, active, key, now,
        )?;
        Ok((now, pager))
    }

    #[cfg(target_arch = "riscv64")]
    pub(super) unsafe fn dispatch_ordinary_creating(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
        active: ActiveMemoryControlFact,
        creating: Creating,
    ) -> Result<[u64; 3], KernelStatus> {
        let (current, _, _) = validate_formal_current_active_mm_service_trap(target, execution)?;
        if current.process() != active.start().process {
            return Err(KernelStatus::StalePermit);
        }
        let descriptor = *(&*core::ptr::addr_of!((*target).lifecycle))
            .process_handle_table(current.process())?
            .resolve(
                request.descriptor,
                HandleType::Buffer,
                crate::capability::BUFFER_READ,
            )?;
        let key = creating.creator_key();
        let (now, pager) =
            Self::recheck_ordinary_creating_effect(target, request, descriptor, active, key)?;
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let workspace =
            (&*core::ptr::addr_of!((*target).boot)).workspace_memory_identity(ledger)?;
        if (&*core::ptr::addr_of!((*target).resident)).initialized_generation()
            != Some(active.generation())
        {
            return Err(KernelStatus::StalePermit);
        }
        match creating {
            Creating::Window(window) => {
                let slot = window.slot as usize;
                if matches!(window.kind, Kind::OutputRO | Kind::OutputRX) {
                    let id = {
                        let control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
                        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
                        let (assembler, authority, launch, _) = control
                            .rechecked_retained_ordinary_creator_inputs(
                                lifecycle, active, key, now,
                            )?;
                        let mut hash = [0; 32];
                        for (i, word) in window.hash.iter().enumerate() {
                            hash[i * 8..i * 8 + 8].copy_from_slice(&word.to_le_bytes());
                        }
                        control.prepare_retained_ordinary_output(
                            lifecycle,
                            &mut *core::ptr::addr_of_mut!((*target).objects),
                            active,
                            key,
                            assembler,
                            authority,
                            launch,
                            now,
                            workspace,
                            OrdinaryOutputSpec {
                                canonical_slot: slot,
                                byte_length: window
                                    .pages
                                    .checked_mul(4096)
                                    .ok_or(KernelStatus::InvalidDescriptor)?,
                                object_hash: hash,
                                execute: window.kind == Kind::OutputRX,
                            },
                        )?
                    };
                    let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
                    let creation = objects.ordinary_output_creation(id)?;
                    let resident =
                        (&mut *core::ptr::addr_of_mut!((*target).resident)).authority_mut()?;
                    let gateway = (&mut *core::ptr::addr_of_mut!((*target).boot))
                        .ordinary_creation_gateway(ledger, active)?;
                    let result = objects
                        .provision_ordinary_output_one_with(
                            id,
                            creation.owner,
                            resident,
                            gateway,
                            || {
                                Self::recheck_ordinary_creating_effect(
                                    target, request, descriptor, active, key,
                                )
                                .map(|_| ())
                            },
                        );
                    // The original global namespace barrier follows real Prepare
                    // custody even when the creating attempt must return an error.
                    (&mut *core::ptr::addr_of_mut!((*target).memory_control))
                        .settle_ordinary_output_prepare_barrier(objects, id)?;
                    let done = result.map_err(ordinary_creating_failure_status)?;
                    if !done {
                        return Err(KernelStatus::WouldBlock);
                    }
                    Ok([
                        creation.virtual_reservation.mapping.id,
                        u64::from(creation.owner.layout_generation()),
                        window.pages,
                    ])
                } else {
                    let kind = match window.kind {
                        Kind::PrivateImage => OrdinaryPrivateKind::PrivateImage,
                        Kind::ZeroedPrivate => OrdinaryPrivateKind::ZeroedPrivate,
                        Kind::Stack => OrdinaryPrivateKind::Stack {
                            guard_low_pages: window.guard_low_pages,
                            guard_high_pages: window.guard_high_pages,
                        },
                        _ => unreachable!(),
                    };
                    let has_transaction = {
                    let control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
                    let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
                    control.prepare_retained_ordinary_private(
                        lifecycle,
                        active,
                        key,
                        now,
                        workspace,
                        OrdinaryPrivateSpec {
                            canonical_slot: slot,
                            base: window.base,
                            pages: window.pages,
                            kind,
                            security_class: window.security_class,
                        },
                    )?;
                    control.ordinary_private_transaction(active, key, slot)?.is_some()
                    };
                    if has_transaction {
                        let (fresh, _) = Self::recheck_ordinary_creating_effect(
                            target, request, descriptor, active, key)?;
                        let control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
                        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
                        let gateway = (&mut *core::ptr::addr_of_mut!((*target).boot))
                            .ordinary_creation_gateway(ledger, active)?;
                        control
                            .drive_retained_ordinary_private_transaction(
                                lifecycle, gateway, active, key, slot, fresh,
                            )
                            .map_err(ordinary_creating_failure_status)?;
                        Self::recheck_ordinary_creating_effect(
                            target, request, descriptor, active, key,
                        )?;
                    }
                    let (record, _, ready, _) =
                        (&mut *core::ptr::addr_of_mut!((*target).memory_control))
                            .ordinary_private_window_progress(active, key, slot)?;
                    if !ready {
                        return Err(KernelStatus::WouldBlock);
                    }
                    Ok([record.id.raw(), u64::from(record.generation), window.pages])
                }
            }
            Creating::Fill(fill) => {
                let slot = fill.slot as usize;
                let output = {
                    let control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
                    let lease = control.retained_ordinary_creator_lease_mut(active, key)?;
                    match lease.initial_backings[slot] {
                        Some(OrdinaryInitialBacking::Output(binding)) => Some(binding.id),
                        Some(OrdinaryInitialBacking::Private(_)) => None,
                        None => return Err(KernelStatus::StalePermit),
                    }
                };
                if let Some(id) = output {
                    if fill.bytes != 4096 || fill.staging_va == 0 {
                        return Err(KernelStatus::InvalidDescriptor);
                    }
                    let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
                    let creation = objects.ordinary_output_creation(id)?;
                    if fill.page_index >= creation.byte_length / 4096 {
                        return Err(KernelStatus::InvalidDescriptor);
                    }
                    let resident =
                        (&mut *core::ptr::addr_of_mut!((*target).resident)).authority_mut()?;
                    if !resident.cache_page_write_confirmed(
                        creation.residency,
                        fill.page_index,
                        fill.bytes,
                    )? {
                        let control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
                        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
                        control.snapshot_current_ordinary_output_page(
                            lifecycle,
                            objects,
                            active,
                            key,
                            slot,
                            fill.page_index,
                            fill.staging_va,
                            fill.bytes as usize,
                            now,
                        )?;
                        let (fresh, _) = Self::recheck_ordinary_creating_effect(
                            target, request, descriptor, active, key,
                        )?;
                        let control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
                        let gateway = (&mut *core::ptr::addr_of_mut!((*target).boot))
                            .ordinary_creation_gateway(ledger, active)?;
                        control
                            .drive_retained_ordinary_output_write(
                                lifecycle,
                                objects,
                                resident,
                                gateway,
                                active,
                                key,
                                slot,
                                fill.page_index,
                                fresh,
                            )
                            .map_err(ordinary_creating_failure_status)?;
                        Self::recheck_ordinary_creating_effect(
                            target, request, descriptor, active, key,
                        )?;
                    }
                } else {
                    // Materialize, Initialize and InitAck are individually bounded and
                    // reauthenticated. Only the original window's confirmed prefix ends replay.
                    for _ in 0..3 {
                        let (fresh, _) = Self::recheck_ordinary_creating_effect(
                            target, request, descriptor, active, key,
                        )?;
                        let control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
                        let (record, kind, ready, initialized) =
                            control.ordinary_private_window_progress(active, key, slot)?;
                        let zero = kind == OrdinaryPrivateKind::ZeroedPrivate;
                        if zero != (fill.staging_va == 0 && fill.bytes == 0)
                            || (!zero && fill.bytes == 0)
                            || fill.page_index >= record.size / 4096
                            || fill.page_index > initialized
                            || !ready
                        {
                            return Err(KernelStatus::InvalidDescriptor);
                        }
                        if fill.page_index < initialized {
                            return Ok([key, fill.slot, fill.page_index]);
                        }
                        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
                        let resident =
                            (&mut *core::ptr::addr_of_mut!((*target).resident)).authority_mut()?;
                        let gateway = (&mut *core::ptr::addr_of_mut!((*target).boot))
                            .ordinary_creation_gateway(ledger, active)?;
                        control
                            .materialize_retained_ordinary_private_page(
                                lifecycle, resident, gateway, active, key, slot, fresh,
                            )
                            .map_err(ordinary_creating_failure_status)?;
                        Self::recheck_ordinary_creating_effect(
                            target, request, descriptor, active, key,
                        )?;
                        let control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
                        let fresh = Self::formal_boot_now(target)?;
                        if zero {
                            control.prepare_retained_ordinary_zero_page(
                                lifecycle, active, key, slot, fresh,
                            )?;
                        } else {
                            control.snapshot_current_ordinary_private_page(
                                lifecycle,
                                active,
                                key,
                                slot,
                                fresh,
                                fill.staging_va,
                                fill.bytes as usize,
                            )?;
                        }
                        let (fresh, _) = Self::recheck_ordinary_creating_effect(
                            target, request, descriptor, active, key,
                        )?;
                        let control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
                        control
                            .drive_retained_ordinary_private_init(
                                lifecycle, resident, gateway, active, key, slot, fresh,
                            )
                            .map_err(ordinary_creating_failure_status)?;
                        Self::recheck_ordinary_creating_effect(
                            target, request, descriptor, active, key,
                        )?;
                    }
                    return Err(KernelStatus::WouldBlock);
                }
                Ok([key, fill.slot, fill.page_index])
            }
            Creating::SealOutput(seal) => {
                let control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
                let binding = control
                    .retained_ordinary_creator_lease_mut(active, key)?
                    .ordinary_output(seal.slot as usize)
                    .ok_or(KernelStatus::StalePermit)?;
                let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
                let creation = objects.ordinary_output_creation(binding.id)?;
                if objects
                    .sealed_ordinary_output_page(binding.id, creation.owner, 0)
                    .is_err()
                {
                    let resident =
                        (&mut *core::ptr::addr_of_mut!((*target).resident)).authority_mut()?;
                    let gateway = (&mut *core::ptr::addr_of_mut!((*target).boot))
                        .ordinary_creation_gateway(ledger, active)?;
                    objects
                        .seal_ordinary_output_with(
                            binding.id, creation.owner, resident, gateway,
                            || Self::recheck_ordinary_creating_effect(
                                target, request, descriptor, active, key).map(|_| ()),
                        )
                        .map_err(ordinary_creating_failure_status)?;
                    Self::recheck_ordinary_creating_effect(
                        target, request, descriptor, active, key,
                    )?;
                }
                Ok([key, seal.slot, 0])
            }
            Creating::PrepareLayout(layout) => {
                let mut placements = [(0usize, 0u64); crate::lifecycle::MAX_LAYOUT_MAPPINGS];
                let mut count = 0;
                for (slot, base) in layout.bases.into_iter().enumerate() {
                    if base != 0 {
                        placements[count] = (slot, base);
                        count += 1;
                    }
                }
                (&mut *core::ptr::addr_of_mut!((*target).memory_control))
                    .prepare_retained_ordinary_initial_layout(
                        &mut *core::ptr::addr_of_mut!((*target).lifecycle),
                        &mut *core::ptr::addr_of_mut!((*target).fault),
                        &*core::ptr::addr_of!((*target).objects),
                        active,
                        key,
                        &placements[..count],
                        pager,
                        now,
                    )?;
                Ok([key, count as u64, 0])
            }
            Creating::PreparePage(page) => {
                (&mut *core::ptr::addr_of_mut!((*target).memory_control))
                    .prepare_retained_ordinary_initial_layout_page(
                        &mut *core::ptr::addr_of_mut!((*target).lifecycle),
                        &*core::ptr::addr_of!((*target).fault),
                        (&mut *core::ptr::addr_of_mut!((*target).resident)).authority_mut()?,
                        &*core::ptr::addr_of!((*target).objects),
                        active,
                        key,
                        page.slot as usize,
                        page.page_index,
                        now,
                    )?;
                Ok([key, page.slot, page.page_index])
            }
            Creating::SealLayout(seal) => {
                let control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
                let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
                let objects = &*core::ptr::addr_of!((*target).objects);
                let lease = control.retained_ordinary_creator_lease_mut(active, key)?;
                let candidate =
                    lifecycle.ordinary_creating_seal_candidate(lease, objects, seal, pager)?;
                let existing =
                    lifecycle.preflight_ordinary_sealed_handle(lease, active.start().process)?;
                let object = if let Some((_, held)) = existing {
                    if held != candidate {
                        return Err(KernelStatus::StalePermit);
                    }
                    lease.address_space_object()
                } else {
                    control.seal_retained_ordinary_initial_layout(
                        lifecycle,
                        &*core::ptr::addr_of!((*target).fault),
                        (&mut *core::ptr::addr_of_mut!((*target).resident)).authority_mut()?,
                        objects,
                        active,
                        key,
                        candidate,
                        now,
                    )?
                };
                let lease = control.retained_ordinary_creator_lease_mut(active, key)?;
                let handle = lifecycle.commit_ordinary_sealed_handle(
                    lease,
                    active.start().process,
                    object,
                    existing.map(|v| v.0),
                );
                Ok([
                    handle.raw(),
                    candidate.generation,
                    u64::from(candidate.layout_generation),
                ])
            }
            Creating::Selectors(_) => Err(KernelStatus::InvalidDescriptor),
        }
    }
}

fn ordinary_creating_failure_status(
    error: crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure,
) -> KernelStatus {
    use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::*;
    match error {
        NotSent(status) => status,
        Rejected(_) | Uncertain => KernelStatus::WouldBlock,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FormalOrdinaryResultProof {
    pub(super) transfer: crate::lifecycle::OrdinaryAddressSpaceTransfer,
    pub(super) address_space_handle: RawHandle,
    pub(super) address_space_capability: Capability,
    pub(super) metadata_handle: RawHandle,
    pub(super) metadata_capability: Capability,
    pub(super) metadata: shared::memory_service::MmOrdinaryPreparedMetadata,
}

/// Call-local IPC adapter, borrowing the same Object/MemoryControl owners. It
/// cannot retain an AS or mint a transfer: only the prepared exact pair is allowed.
pub(super) struct FormalOrdinaryReplyObjects<'a> {
    pub(super) objects: &'a mut ProductionObjects,
    pub(super) control: &'a mut crate::memory_control::MemoryControlAuthority,
    pub(super) proof: FormalOrdinaryResultProof,
    pub(super) publish: bool,
}

/// Delivery and local Close need the original AS owner, but grant no new IPC
/// transfer permission. The publication router below alone admits the exact pair.
pub(super) struct FormalOrdinaryObjects<'a> {
    pub objects: &'a mut ProductionObjects,
    pub control: &'a mut MemoryControlAuthority,
}
impl ObjectAccess for FormalOrdinaryObjects<'_> {
    fn current_revocation(&self, object: ObjectRef) -> Result<security::RevocationStamp, KernelStatus> {
        if object.kind == HandleType::AddressSpace { self.control.ordinary_address_space_revocation(object) }
        else { self.objects.current_revocation(object) }
    }
    fn preflight_handle_duplicate(&self, object: ObjectRef) -> Result<(), KernelStatus> {
        if object.kind == HandleType::AddressSpace { Ok(()) }
        else { self.objects.preflight_handle_duplicate(object) }
    }
    fn preflight_final_reference_release(&self, object: ObjectRef, count: u32) -> Result<(), KernelStatus> {
        if object.kind == HandleType::AddressSpace {
            self.control.preflight_ordinary_address_space_reference_release(object, count)
        } else { self.objects.preflight_final_reference_release(object, count) }
    }
    fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> { self.objects.buffer_len(object) }
    fn read_buffer_exact(&self, object: ObjectRef, output: &mut [u8]) -> Result<(), KernelStatus> {
        self.objects.read_buffer_exact(object, output)
    }
    fn preflight_generic_ipc_transfer(&self, object: ObjectRef) -> Result<(), KernelStatus> {
        if object.kind == HandleType::AddressSpace { Err(KernelStatus::OperationDenied) }
        else { self.objects.preflight_generic_ipc_transfer(object) }
    }
    fn ipc_bulk_buffer_for_invocation(&self, invocation: ObjectRef) -> Result<Option<ObjectRef>, KernelStatus> {
        self.objects.ipc_bulk_buffer_for_invocation(invocation)
    }
    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        if object.kind == HandleType::AddressSpace { Err(KernelStatus::OperationDenied) }
        else { self.objects.retain(object) }
    }
    fn release(&mut self, object: ObjectRef) {
        if object.kind == HandleType::AddressSpace { self.control.release_ordinary_address_space_reference(object); }
        else { self.objects.release(object); }
    }
}

impl ObjectAccess for FormalOrdinaryReplyObjects<'_> {
    fn current_revocation(&self, object: ObjectRef) -> Result<security::RevocationStamp, KernelStatus> {
        if object == self.proof.address_space_capability.object {
            self.control.ordinary_address_space_revocation(object)
        } else { self.objects.current_revocation(object) }
    }
    fn preflight_handle_duplicate(&self, object: ObjectRef) -> Result<(), KernelStatus> {
        if object.kind == HandleType::AddressSpace { Ok(()) }
        else { self.objects.preflight_handle_duplicate(object) }
    }
    fn preflight_final_reference_release(&self, object: ObjectRef, count: u32) -> Result<(), KernelStatus> {
        if object == self.proof.address_space_capability.object {
            self.control.preflight_ordinary_address_space_reference_release(object, count)
        } else { self.objects.preflight_final_reference_release(object, count) }
    }
    fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> { self.objects.buffer_len(object) }
    fn read_buffer_exact(&self, object: ObjectRef, output: &mut [u8]) -> Result<(), KernelStatus> {
        self.objects.read_buffer_exact(object, output)
    }
    fn preflight_generic_ipc_transfer(&self, object: ObjectRef) -> Result<(), KernelStatus> {
        if object == self.proof.address_space_capability.object { return Ok(()); }
        if object.kind == HandleType::Buffer && object != self.proof.metadata_capability.object {
            return Err(KernelStatus::UnsupportedOperation);
        }
        self.objects.preflight_generic_ipc_transfer(object)
    }
    fn ipc_bulk_buffer_for_invocation(&self, invocation: ObjectRef) -> Result<Option<ObjectRef>, KernelStatus> {
        self.objects.ipc_bulk_buffer_for_invocation(invocation)
    }
    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        if object.kind == HandleType::AddressSpace { Err(KernelStatus::OperationDenied) }
        else { self.objects.retain(object) }
    }
    fn release(&mut self, object: ObjectRef) {
        if object == self.proof.address_space_capability.object {
            self.control.release_ordinary_address_space_reference(object);
        } else { self.objects.release(object); }
    }
    fn commit_result_attachment_publication(&mut self, published: crate::capability::PublishedResultAttachments) {
        assert!(self.publish);
        self.control.commit_ordinary_address_space_transfer(self.proof.transfer, &published);
        self.publish = false;
    }
}

impl<PUB> ProductionRuntimeAuthority<PUB>
where PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    #[cfg(target_arch = "riscv64")]
    pub(super) unsafe fn dispatch_ordinary_start_prepare(
        target: *mut Self, caller: StartFact, request: CapInvokeRequest,
    ) -> Result<TrapResultWords, KernelStatus> {
        if request.control.mode() != InvokeMode::Blocking
            || request.control.inline_count() != 0 || request.control.attachment_count() != 1
            || request.inline_words != [0, 0] || !request.deadline.is_well_formed()
            || request.deadline.clock_epoch == 0 || request.descriptor == RawHandle::INVALID
        { return Err(KernelStatus::InvalidDescriptor); }
        let now = Self::formal_boot_now(target)?;
        if request.deadline.clock_epoch != now.clock_epoch { return Err(KernelStatus::ClockEpochMismatch); }
        if request.deadline.ticks <= now.ticks { return Err(KernelStatus::DeadlineExceeded); }
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let objects = &*core::ptr::addr_of!((*target).objects);
        let control = &*core::ptr::addr_of!((*target).memory_control);
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let table = lifecycle.process_handle_table(caller.process)?;
        let parsed = read_invocation_descriptor(table, objects, request.descriptor, 1, now)?;
        if parsed.delegation_parent().is_some() || parsed.own_guard().is_some() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let attachment = parsed.attachments()[0];
        if attachment.mode != TransferMode::Move || attachment.requested != security::GrantBounds::new(
            Rights::NONE, Deadline::new(0, 0), 0, 0)
        { return Err(KernelStatus::InvalidDescriptor); }
        let as_cap = *table.resolve(attachment.source, HandleType::AddressSpace, Rights::NONE)?;
        let (_, lease) = control.ordinary_address_space_owner(as_cap.object)?.ok_or(KernelStatus::StalePermit)?;
        let active = ledger.retained_mm_memory_control_fact().map_err(published_root_closure_status)?;
        ledger.validate_active_memory_control(active)?;
        lifecycle.preflight_ordinary_start_prepare_call(lease, active, caller.process,
            request.target, parsed.words(), now)?;
        as_cap.grant.permits(Rights::NONE, now, 0, control.ordinary_address_space_revocation(as_cap.object)?)
            .map_err(map_grant_use_error)?;
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        let prepared = Self::start_prepare_ordinary_creator_with_wait_source(
            lifecycle, waits, caller.process, request.target, parsed.words(),
            attachment.source, now,
        )?;
        Ok(TrapResultWords { words: [KernelStatus::Success as u64,
            prepared.process.raw(), prepared.permit.raw(), 0] })
    }

    /// The caller has authenticated the original creator/AS admission. Keep the intrinsic
    /// source and actual StartPrepare in the same joint, including every failure rollback.
    #[cfg(any(test, target_arch = "riscv64"))]
    #[inline(always)]
    pub(crate) fn start_prepare_ordinary_creator_with_wait_source(
        lifecycle: &mut ProductionLifeAuthority<PUB>,
        waits: &mut ProductionWaitCore,
        caller: ObjectRef,
        authority: RawHandle,
        words: &[u64],
        address_space: RawHandle,
        now: Deadline,
    ) -> Result<crate::lifecycle::PreparedLaunch, KernelStatus> {
        // Reserve the original intrinsic wait facet before StartPrepare can consume
        // the AddressSpace. A failed Prepare destroys only this unpublished source.
        let source = waits.create_source()?;
        match waits.publish_readiness(source, shared::kernel_abi::START_PERMIT_READY_COMMIT_ELIGIBLE) {
            Ok(wakes) => assert!(wakes.as_slice().is_empty()),
            Err(status) => {
                let wakes = waits.destroy_source(source).expect("private source has no observer");
                assert!(wakes.as_slice().is_empty());
                return Err(status);
            }
        }
        let prepared = match lifecycle.start_prepare_ordinary_creator(caller, authority,
            words, address_space, now) {
            Ok(prepared) => prepared,
            Err(status) => {
                let wakes = waits.destroy_source(source).expect("failed Prepare kept source private");
                assert!(wakes.as_slice().is_empty());
                return Err(status);
            }
        };
        let permit = lifecycle.resolve_process_handle_object(caller, prepared.permit,
            HandleType::StartPermit, Rights::NONE).expect("same actual StartPrepare result");
        lifecycle.bind_ordinary_start_permit_wait_source(permit, source, waits)
            .expect("the fresh private source and exact ordinary permit were jointly prepared");
        Ok(prepared)
    }

    #[cfg(any(test, target_arch = "riscv64"))]
    pub(super) unsafe fn validate_ordinary_prepared_result(
        target: *mut Self, provider: ObjectRef, caller: StartFact,
        invocation: ObjectRef, request: InvocationRequest, reply: Option<ReplyRequest>,
        now: Deadline, prepared: Option<FormalOrdinaryResultProof>,
    ) -> Result<FormalOrdinaryResultProof, KernelStatus> {
        use shared::memory_service::{MmOrdinaryPhase, MmOrdinaryPreparedMetadata,
            MM_ORDINARY_PREPARED_METADATA_BYTES, MM_SYSTEM_MEMORY_OPERATION_ORDINARY_BEGIN};
        if request.operation != MM_SYSTEM_MEMORY_OPERATION_ORDINARY_BEGIN
            || request.descriptor_word_count != 3
            || request.descriptor_words[..3] != [MmOrdinaryPhase::Finalize as u64, 0, 0]
        { return Err(KernelStatus::InvalidDescriptor); }
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let objects = &*core::ptr::addr_of!((*target).objects);
        let control = &*core::ptr::addr_of!((*target).memory_control);
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let table = lifecycle.process_handle_table(provider)?;
        let (as_handle, as_cap, metadata_handle, metadata_cap, metadata) = if let Some(held) = prepared {
            let caller_table = lifecycle.process_handle_table(caller.process)?;
            crate::capability::preflight_exact_result_move_pair(table, caller_table, invocation,
                [(held.address_space_handle, held.address_space_capability),
                 (held.metadata_handle, held.metadata_capability)])?;
            (held.address_space_handle, held.address_space_capability,
                held.metadata_handle, held.metadata_capability, held.metadata)
        } else {
            let reply = reply.ok_or(KernelStatus::InvalidDescriptor)?;
            if reply.attachment_count != 2 { return Err(KernelStatus::InvalidDescriptor); }
            let parsed = read_invocation_descriptor(table, objects, reply.descriptor, 2, now)?;
            if !parsed.words().is_empty() || parsed.delegation_parent().is_some() || parsed.own_guard().is_some() {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let pair = parsed.attachments();
            let as_cap = *table.resolve(pair[0].source, HandleType::AddressSpace, Rights::NONE)?;
            let metadata_cap = *table.resolve(pair[1].source, HandleType::Buffer, crate::capability::BUFFER_READ)?;
            let zero = security::GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0);
            if pair[0].mode != TransferMode::Move || pair[0].requested != zero
                || pair[1].mode != TransferMode::Move || pair[1].requested != metadata_cap.grant.bounds
                || as_cap.is_borrowed() || metadata_cap.is_borrowed()
                || objects.buffer_len(metadata_cap.object)? != MM_ORDINARY_PREPARED_METADATA_BYTES
            { return Err(KernelStatus::InvalidDescriptor); }
            let mut bytes = [0; MM_ORDINARY_PREPARED_METADATA_BYTES];
            objects.read_buffer_exact(metadata_cap.object, &mut bytes)?;
            let metadata = MmOrdinaryPreparedMetadata::decode(&bytes).map_err(|_| KernelStatus::InvalidDescriptor)?;
            if reply.inline != [metadata.creator_key, shared::memory_service::MmOrdinaryState::Prepared as u64] {
                return Err(KernelStatus::InvalidDescriptor);
            }
            (pair[0].source, as_cap, pair[1].source, metadata_cap, metadata)
        };
        let cap = table.resolve(shared::system_boot::mm_memory_control_handle(), HandleType::MemoryControl, Rights::NONE)?;
        let active = control.active_fact(cap.object, lifecycle.start_fact(provider)?)?;
        ledger.validate_active_memory_control(active)?;
        let transfer = control.preflight_ordinary_address_space_transfer(lifecycle, active,
            metadata.creator_key, caller, invocation, metadata, now)?;
        if as_cap.object != ObjectRef::new(HandleType::AddressSpace, metadata.address_space.slot(),
            metadata.address_space.generation()).ok_or(KernelStatus::InvalidDescriptor)?
        { return Err(KernelStatus::StalePermit); }
        as_cap.grant.permits(Rights::NONE, now, 0, control.ordinary_address_space_revocation(as_cap.object)?)
            .map_err(crate::capability::map_grant_use_error)?;
        metadata_cap.grant.permits(crate::capability::BUFFER_READ, now, 0, objects.current_revocation(metadata_cap.object)?)
            .map_err(crate::capability::map_grant_use_error)?;
        let proof = FormalOrdinaryResultProof { transfer, address_space_handle: as_handle,
            address_space_capability: as_cap, metadata_handle, metadata_capability: metadata_cap, metadata };
        if prepared.is_some_and(|held| held != proof) { return Err(KernelStatus::StalePermit); }
        Ok(proof)
    }
}
