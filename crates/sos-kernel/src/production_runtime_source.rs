//! Current-MM Source factory composite. All projections remain under the original runtime
//! mutation gate; the original Source and imported namespace retain physical/replay truth.

#[cfg(test)]
#[path = "production_runtime_source_tests.rs"]
mod tests;

use super::*;
use crate::objects::BulkBufferLocalWindowAccess;
use shared::{
    memory_control_source::{
        MemoryControlSourceAction as Action, MemoryControlSourceObservation,
        MemoryControlSourceRequest,
    },
    memory_service::MmSourceFactoryState as State,
    sealed_object::ContentBinding,
};

fn ordinary_stack_exchange_failure_status(
    failure: crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure,
) -> KernelStatus {
    use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure;
    match failure {
        WorkspaceMemoryExchangeFailure::NotSent(status) => status,
        WorkspaceMemoryExchangeFailure::Uncertain | WorkspaceMemoryExchangeFailure::Rejected(_) => KernelStatus::WouldBlock,
    }
}

impl<PUB> ProductionRuntimeAuthority<PUB>
where
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    /// Initial result admission selects the original occupied lease before IPC Move escrow.
    pub(super) unsafe fn validate_source_result(
        target: *mut Self,
        provider: ObjectRef,
        caller: StartFact,
        request: InvocationRequest,
        now: Deadline,
    ) -> Result<FormalMmDelegatedResultProof, KernelStatus> {
        Self::validate_source_result_phase(target, provider, caller, request, now, None)
    }

    pub(super) unsafe fn revalidate_source_result(
        target: *mut Self,
        provider: ObjectRef,
        caller: StartFact,
        request: InvocationRequest,
        now: Deadline,
        invocation: ObjectRef,
        expected: FormalMmDelegatedResultProof,
    ) -> Result<FormalMmDelegatedResultProof, KernelStatus> {
        Self::validate_source_result_phase(
            target,
            provider,
            caller,
            request,
            now,
            Some((invocation, expected)),
        )
    }

    unsafe fn validate_source_result_phase(
        target: *mut Self,
        provider: ObjectRef,
        caller: StartFact,
        request: InvocationRequest,
        now: Deadline,
        prepared: Option<(ObjectRef, FormalMmDelegatedResultProof)>,
    ) -> Result<FormalMmDelegatedResultProof, KernelStatus> {
        if request.operation != shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_SEAL_SOURCE {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let control = &*core::ptr::addr_of!((*target).memory_control);
        let objects = &*core::ptr::addr_of!((*target).objects);
        let table = lifecycle.process_handle_table(provider)?;
        let cap = table.resolve(
            shared::system_boot::mm_memory_control_handle(),
            HandleType::MemoryControl,
            security::Rights::NONE,
        )?;
        let active = control.active_fact(cap.object, lifecycle.start_fact(provider)?)?;
        ledger.validate_active_memory_control(active)?;
        let producer = crate::capability::SourceProducerKey {
            boot_generation: active.generation().raw(),
            control: active.object(),
            control_epoch: active.control_epoch(),
            process: provider,
            lifecycle_epoch: active.start().lifecycle_epoch.raw(),
            operation_id: request.inline[1],
        };
        let id = objects
            .find_source_factory_producer(producer)?
            .ok_or(KernelStatus::StalePermit)?;
        control.validate_source_producer_admission(objects, id)?;
        let creation = objects.source_creation(id)?;
        if creation.keeper
            != (crate::objects::PackageKeeper {
                process: caller.process,
                lifecycle_epoch: caller.lifecycle_epoch,
            })
        {
            return Err(KernelStatus::StalePermit);
        }
        let observation = objects.source_observation(id)?;
        let (source_handle, source_capability) = if let Some((invocation, expected)) = prepared {
            let FormalMmDelegatedResultProof::Source {
                source_handle,
                source_capability,
            } = expected
            else {
                return Err(KernelStatus::StalePermit);
            };
            if source_capability.object != id.object() {
                return Err(KernelStatus::StalePermit);
            }
            crate::capability::preflight_exact_result_move(
                table,
                lifecycle.process_handle_table(caller.process)?,
                invocation,
                source_handle,
                source_capability,
            )?;
            (source_handle, source_capability)
        } else {
            table
                .unique_occupied_handle_for_object(id.object())?
                .ok_or(KernelStatus::StalePermit)?
        };
        source_capability
            .grant
            .permits(
                security::Rights::from_bits(shared::sealed_object::SOURCE_RIGHT_READ),
                now,
                observation.content.page_count(),
                objects.current_revocation(id.object())?,
            )
            .map_err(map_grant_use_error)?;
        Ok(FormalMmDelegatedResultProof::Source {
            source_handle,
            source_capability,
        })
    }

    /// Package carries the original MM-created Source to the exact authenticated assembler
    /// request. Its keeper and physical owner stay unchanged through the unique result Move.
    pub(super) unsafe fn validate_package_source_result(
        target: *mut Self,
        provider: ObjectRef,
        caller: StartFact,
        request: InvocationRequest,
        reply: Option<ReplyRequest>,
        now: Deadline,
        prepared: Option<(ObjectRef, FormalMmDelegatedResultProof)>,
    ) -> Result<FormalMmDelegatedResultProof, KernelStatus> {
        if request.operation != shared::package_catalog_service::ACQUIRE_SOURCE
            || request.expected_interface_revision
                != shared::package_catalog_service::INTERFACE_REVISION
            || request.inline_count != 0
            || request.inline != [0, 0]
            || request.descriptor_word_count != 5
            || request.attachment_count != 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let control = &*core::ptr::addr_of!((*target).memory_control);
        let objects = &*core::ptr::addr_of!((*target).objects);
        let table = lifecycle.process_handle_table(provider)?;
        let (source_handle, source_capability) = if let Some((invocation, expected)) = prepared {
            // The original IPC prepared terminal owns the admitted inline result. Revalidate
            // its saved exact Source escrow; do not read a new provider result descriptor.
            let FormalMmDelegatedResultProof::Source {
                source_handle,
                source_capability,
            } = expected
            else {
                return Err(KernelStatus::StalePermit);
            };
            crate::capability::preflight_exact_result_move(
                table,
                lifecycle.process_handle_table(caller.process)?,
                invocation,
                source_handle,
                source_capability,
            )?;
            (source_handle, source_capability)
        } else {
            let reply = reply.ok_or(KernelStatus::InvalidDescriptor)?;
            let parsed = read_invocation_descriptor(table, objects, reply.descriptor, 1, now)?;
            if parsed.attachments().len() != 1 {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let handle = parsed.attachments()[0].source;
            let capability = *table.resolve(
                handle,
                HandleType::Source,
                security::Rights::from_bits(shared::sealed_object::SOURCE_RIGHT_READ),
            )?;
            (handle, capability)
        };
        let id = crate::objects::SourceId::from_object(source_capability.object)?;
        let creation = objects.source_creation(id)?;
        let provider_start = lifecycle.start_fact(provider)?;
        let active = control.active_fact(
            creation.producer.control,
            lifecycle.start_fact(creation.producer.process)?,
        )?;
        ledger.validate_active_memory_control(active)?;
        if creation.producer
            != (crate::capability::SourceProducerKey {
                boot_generation: active.generation().raw(),
                control: active.object(),
                control_epoch: active.control_epoch(),
                process: active.start().process,
                lifecycle_epoch: active.start().lifecycle_epoch.raw(),
                operation_id: creation.producer.operation_id,
            })
            || creation.keeper
                != (crate::objects::PackageKeeper {
                    process: provider,
                    lifecycle_epoch: provider_start.lifecycle_epoch,
                })
        {
            return Err(KernelStatus::StalePermit);
        }
        control.validate_source_producer_admission(objects, id)?;
        let observation = objects.source_observation(id)?;
        let mut revision = [0; 32];
        for (index, word) in request.descriptor_words[..4].iter().enumerate() {
            revision[index * 8..index * 8 + 8].copy_from_slice(&word.to_le_bytes());
        }
        if observation.content.publication.revision != revision
            || observation.content.object_index != request.descriptor_words[4]
            || reply.is_some_and(|reply| {
                reply.inline
                    != [
                        observation.content.byte_length,
                        observation.content.maximum_permissions,
                    ]
            })
        {
            return Err(KernelStatus::StalePermit);
        }
        source_capability
            .grant
            .permits(
                security::Rights::from_bits(shared::sealed_object::SOURCE_RIGHT_READ),
                now,
                observation.content.page_count(),
                objects.current_revocation(id.object())?,
            )
            .map_err(map_grant_use_error)?;
        Ok(FormalMmDelegatedResultProof::Source {
            source_handle,
            source_capability,
        })
    }

    /// Resolve the actual received Package Invocation, not an MM-provided caller or binding.
    unsafe fn authenticate_source_invocation(
        target: *mut Self,
        active: crate::memory_control::ActiveMemoryControlFact,
        current_identity: SealedCaller,
        request: MemoryControlSourceRequest,
        now: Deadline,
    ) -> Result<
        (
            crate::objects::PackageKeeper,
            InvocationRequest,
            Option<ContentBinding>,
            Option<(ObjectRef, shared::kernel_abi::BufferLocalWindowObservation)>,
        ),
        KernelStatus,
    > {
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let table = lifecycle.process_handle_table(active.start().process)?;
        let reply_cap = *table.resolve(request.reply, HandleType::Reply, REPLY_USE)?;
        let replies = &*core::ptr::addr_of!((*target).replies);
        let (invocation, reply) =
            replies.binding_for_use(reply_cap.object, active.start().process)?;
        reply_cap
            .grant
            .permits(
                REPLY_USE,
                now,
                1,
                replies.current_revocation(reply_cap.object)?,
            )
            .map_err(map_grant_use_error)?;
        let endpoint = table
            .resolve(
                shared::system_boot::mm_system_memory_endpoint_handle(),
                HandleType::Endpoint,
                canonical_mm_provider_wait_rights(),
            )?
            .object;
        let route = {
            let endpoints = &mut *core::ptr::addr_of_mut!((*target).endpoints);
            let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
            EndpointAuthority::new(endpoints, waits).route(endpoint)?
        };
        validate_formal_provider_endpoint_route(
            ledger,
            shared::system_boot::C3_MM_ROOT_INDEX,
            shared::system_boot::mm_system_memory_endpoint_handle(),
            route,
            active.start().process,
            current_identity,
        )?;
        let invocations = &mut *core::ptr::addr_of_mut!((*target).invocations);
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        let authority = InvocationAuthority::new(invocations, waits);
        if !authority.is_pending(invocation)? {
            return Err(KernelStatus::AlreadyCompleted);
        }
        if reply.deadline.clock_epoch != now.clock_epoch {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        if now.ticks >= reply.deadline.ticks {
            return Err(KernelStatus::DeadlineExceeded);
        }
        if authority.reply_binding(invocation)? != reply {
            return Err(KernelStatus::StalePermit);
        }
        let caller = lifecycle.start_fact(reply.caller)?;
        ledger.validate_source_factory_caller(caller, active.generation())?;
        let live_request = authority.request(invocation)?;
        let disposition = authority.bulk_terminal_disposition(invocation)?;
        validate_formal_ordinary_invocation_wait_provenance(
            ledger,
            shared::system_boot::PACKAGE_ROOT_INDEX as u32,
            shared::system_boot::C3_MM_ROOT_INDEX,
            lifecycle.sealed_caller(caller.process)?,
            route,
            current_identity,
            endpoint,
            reply,
            authority.call_context(invocation)?,
            authority.audit_binding(invocation)?,
            live_request,
            authority.expects_reply(invocation)?,
            disposition,
        )?;
        validate_formal_ordinary_invocation_wait_policy(ledger, route, live_request, disposition)?;
        let expected = match request.action {
            Action::Begin => shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_BEGIN_SOURCE,
            Action::Write => shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_WRITE_SOURCE,
            Action::Seal => shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_SEAL_SOURCE,
            Action::Query => shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_QUERY_SOURCE,
            Action::Cancel => shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_CANCEL_SOURCE,
            Action::Acknowledge => return Err(KernelStatus::InvalidDescriptor),
        };
        if live_request.operation != expected
            || (request.action != Action::Begin
                && live_request.inline[1] != request.residency_operation)
        {
            return Err(KernelStatus::StalePermit);
        }
        let objects = &*core::ptr::addr_of!((*target).objects);
        let mut content = None;
        let mut window = None;
        if matches!(request.action, Action::Begin | Action::Write) {
            let (buffer, handle, rights) =
                crate::capability::borrowed_request_attachment(table, invocation)?;
            if handle != request.buffer || rights != BUFFER_READ {
                return Err(KernelStatus::StalePermit);
            }
            let cap = *table.resolve(handle, HandleType::Buffer, BUFFER_READ)?;
            let buffer_units = u64::from(request.action == Action::Write);
            cap.grant
                .permits(BUFFER_READ, now, buffer_units, objects.current_revocation(buffer)?)
                .map_err(map_grant_use_error)?;
            if request.action == Action::Begin {
                if objects.buffer_len(buffer)? != shared::sealed_object::CONTENT_BINDING_BYTES {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                let mut bytes = [0; shared::sealed_object::CONTENT_BINDING_BYTES];
                objects.read_buffer_exact(buffer, &mut bytes)?;
                let binding = ContentBinding::decode(&bytes)?;
                if binding.byte_length != live_request.inline[1] {
                    return Err(KernelStatus::StalePermit);
                }
                content = Some(binding);
            } else {
                let (actual, binding) = objects
                    .bulk_binding_for_invocation(invocation)?
                    .ok_or(KernelStatus::StalePermit)?;
                if actual != buffer
                    || binding.generation() != active.generation()
                    || binding.owner() != caller.process
                    || binding.owner_space() != caller.address_space
                    || binding.profile_key() != shared::system_boot::PACKAGE_SOURCE_PROFILE_KEY
                    || binding.length() != shared::system_boot::PACKAGE_SOURCE_WINDOW_BYTES as u64
                    || binding.provider() != active.start().process
                    || binding.provider_space() != active.start().address_space
                    || binding.mode() != PageShareMode::ReadBorrowed
                    || binding.endpoint() != endpoint
                    || binding.endpoint_epoch() != route.endpoint_epoch
                    || binding.publication() != route.publication
                {
                    return Err(KernelStatus::StalePermit);
                }
                window = Some((
                    invocation,
                    objects.describe_local_bulk_buffer(
                        buffer,
                        active.start().process,
                        active.start().address_space,
                    )?,
                ));
            }
        }
        Ok((
            crate::objects::PackageKeeper {
                process: caller.process,
                lifecycle_epoch: caller.lifecycle_epoch,
            },
            live_request,
            content,
            window,
        ))
    }

    /// # Safety
    /// The caller holds the artifact's sole runtime mutation gate and passes its actual current
    /// execution. Read-only table authentication ends before the real MM table is mutated.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_source_memory_control(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> TrapResultWords {
        let result = Self::dispatch_source_memory_control_inner(target, execution, request, now);
        match result.and_then(MemoryControlSourceObservation::words) {
            Ok(words) => TrapResultWords {
                words: [KernelStatus::Success as u64, words[0], words[1], words[2]],
            },
            Err(status) => TrapResultWords {
                words: [status as u64, 0, 0, 0],
            },
        }
    }

    #[cfg(target_arch = "riscv64")]
    unsafe fn dispatch_source_memory_control_inner(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> Result<MemoryControlSourceObservation, KernelStatus> {
        let (current, _, identity) =
            validate_formal_current_active_mm_service_trap(target, execution)?;
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let (active, decoded, ceiling) = {
            let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
            let start = lifecycle.start_fact(current.process())?;
            let table = lifecycle.process_handle_table(current.process())?;
            let control = &*core::ptr::addr_of!((*target).memory_control);
            let objects = &*core::ptr::addr_of!((*target).objects);
            let (active, decoded) = control.preflight_source_factory_request(
                start,
                table,
                objects,
                request,
                now,
                1,
                |fact| ledger.validate_active_memory_control(fact),
            )?;
            (
                active,
                decoded,
                table
                    .resolve(
                        request.target,
                        HandleType::MemoryControl,
                        security::Rights::NONE,
                    )?
                    .grant,
            )
        };
        let authenticated = if decoded.reply == RawHandle::INVALID {
            None
        } else {
            Some(Self::authenticate_source_invocation(
                target, active, identity, decoded, now,
            )?)
        };
        let control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
        let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
        let boot = &mut *core::ptr::addr_of_mut!((*target).boot);
        let resident_state = &mut *core::ptr::addr_of_mut!((*target).resident);
        if resident_state.initialized_generation() != Some(active.generation()) {
            return Err(KernelStatus::StalePermit);
        }
        let resident = resident_state.authority_mut()?;
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let mut id = control.lookup_source_factory(active, objects, decoded)?;
        if decoded.action == Action::Begin {
            let (keeper, _, binding, _) = authenticated.ok_or(KernelStatus::StalePermit)?;
            let binding = binding.ok_or(KernelStatus::StalePermit)?;
            // Resource units come from authenticated immutable content, never the MM selector.
            control.preflight_source_factory_request(
                active.start(),
                lifecycle.process_handle_table(current.process())?,
                objects,
                request,
                now,
                binding.page_count(),
                |fact| ledger.validate_active_memory_control(fact),
            )?;
            if control.source_no_owner_receipt(active, objects, decoded)? {
                return Ok(MemoryControlSourceObservation {
                    source_identity: 0,
                    state: State::Unallocated,
                    source: None,
                });
            }
            let creation = control.source_factory_creation(
                active,
                decoded,
                keeper,
                boot.workspace_memory_identity(ledger)?,
                binding,
            )?;
            id = Some(control.reserve_source_factory_producer(
                active,
                lifecycle,
                objects,
                creation,
                boot.workspace_memory_identity(ledger)?,
                |fact| ledger.validate_active_memory_control(fact),
            )?);
        }
        let Some(id) = id else {
            if decoded.action == Action::Cancel {
                control.consume_source_absence(active, objects, decoded, |fact| {
                    ledger.validate_active_memory_control(fact)
                })?;
            }
            if control.source_no_owner_receipt(active, objects, decoded)? {
                return Ok(MemoryControlSourceObservation {
                    source_identity: 0,
                    state: State::Unallocated,
                    source: None,
                });
            }
            return Err(KernelStatus::WouldBlock);
        };
        let creation = objects.source_creation(id)?;
        if let Some((keeper, _, _, _)) = authenticated {
            if keeper != creation.keeper {
                return Err(KernelStatus::StalePermit);
            }
        }
        let mut state = objects.source_factory_state(id)?;
        let mut source = None;
        let map_failure = |failure| match failure {
            crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::NotSent(status) => status,
            crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::Uncertain
            | crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::Rejected(_) => {
                KernelStatus::WouldBlock
            }
        };
        match decoded.action {
            Action::Begin | Action::Query if state == State::Building => {
                boot.source_cache_action(
                    ledger,
                    active,
                    control,
                    objects,
                    resident,
                    id,
                    crate::objects::SourceGatewayAction::Provision,
                )
                .map_err(map_failure)?;
            }
            Action::Write => {
                let (_, live, _, window) = authenticated.ok_or(KernelStatus::StalePermit)?;
                let (invocation, window) = window.ok_or(KernelStatus::StalePermit)?;
                let page_index = live.descriptor_words[0];
                let offset = live.descriptor_words[1];
                let bytes = creation.content.page_bytes(page_index)?;
                if state != State::Building
                    || window.access() != shared::kernel_abi::BUFFER_RIGHT_READ
                    || offset % vm::PAGE_SIZE != 0
                    || offset
                        .checked_add(vm::PAGE_SIZE)
                        .is_none_or(|end| end > window.length())
                {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                let base = window
                    .gva()
                    .checked_add(offset)
                    .ok_or(KernelStatus::InvalidDescriptor)?;
                let mut page = [0; vm::PAGE_SIZE as usize];
                // Each copy retains the existing 480-byte uaccess/PTE ceiling. The unique gate
                // keeps the exact original Borrow and provider mapping live through all copies.
                for (index, chunk) in page
                    .chunks_mut(PROCESS_CONTROL_BUFFER_MAX_BYTES as usize)
                    .enumerate()
                {
                    let address = base + (index * PROCESS_CONTROL_BUFFER_MAX_BYTES as usize) as u64;
                    let permit = lifecycle.prepare_current_source_bulk_read(
                        objects,
                        invocation,
                        address,
                        chunk.len(),
                    )?;
                    if permit.process() != active.start().process
                        || permit.thread() != current.thread()
                        || permit.lifecycle_epoch() != active.start().lifecycle_epoch
                        || permit.address_space() != active.start().address_space
                        || permit.address_space_satp() != current.address_space_satp()
                    {
                        return Err(KernelStatus::StalePermit);
                    }
                    crate::uaccess::copy_from_current_user(permit, chunk)?;
                }
                if page[bytes..].iter().any(|byte| *byte != 0) {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                boot.source_cache_action(
                    ledger,
                    active,
                    control,
                    objects,
                    resident,
                    id,
                    crate::objects::SourceGatewayAction::Write {
                        page_index,
                        bytes: &page[..bytes],
                    },
                )
                .map_err(map_failure)?;
            }
            Action::Cancel => {
                objects.cancel_source_factory(id, lifecycle.live_handles(current.process())?)?;
                boot.source_cache_action(
                    ledger,
                    active,
                    control,
                    objects,
                    resident,
                    id,
                    crate::objects::SourceGatewayAction::Close,
                )
                .map_err(map_failure)?;
            }
            Action::Acknowledge => {
                objects.acknowledge_source_business(id)?;
            }
            _ => {}
        }
        state = objects.source_factory_state(id)?;
        // Query can finish an already recorded Seal intent, but cannot start Seal from Building
        // or recreate a reference which has already entered the real table/result escrow.
        if (decoded.action == Action::Seal && matches!(state, State::Building | State::Sealing))
            || (decoded.action == Action::Query && state == State::Sealing)
        {
            let grant = security::GrantCeiling::new(
                security::GrantBounds::new(
                    security::Rights::from_bits(shared::sealed_object::SOURCE_RIGHT_READ),
                    ceiling.bounds.deadline,
                    creation.content.page_count(),
                    0,
                ),
                id.revocation(),
            );
            let table = lifecycle.live_handles(current.process())?;
            let raw = objects.preflight_source_publication(id, table, grant)?;
            let reference = boot
                .source_cache_action(
                    ledger,
                    active,
                    control,
                    objects,
                    resident,
                    id,
                    crate::objects::SourceGatewayAction::Seal,
                )
                .map_err(map_failure)?
                .expect("first successful Seal owns its original publication token");
            objects.commit_source_publication(table, reference, grant, raw);
            state = State::Sealed;
        }
        if decoded.action == Action::Query && state == State::Closing {
            boot.source_cache_action(
                ledger,
                active,
                control,
                objects,
                resident,
                id,
                crate::objects::SourceGatewayAction::Close,
            )
            .map_err(map_failure)?;
            state = objects.source_factory_state(id)?;
        }
        if decoded.action == Action::Seal && state == State::Sealed {
            // This is the already-held sole local reference. Absence cannot authorize remint.
            source = lifecycle
                .process_handle_table(current.process())?
                .unique_occupied_handle_for_object(id.object())?
                .map(|(raw, _)| raw);
        }
        Ok(MemoryControlSourceObservation {
            source_identity: id.identity(),
            state,
            source,
        })
    }
}

impl<PUB> ProductionRuntimeAuthority<PUB>
where
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    fn ordinary_creator_assembler_root(
        ledger: &BootGenerationLedger,
        active: crate::memory_control::ActiveMemoryControlFact,
        caller: StartFact,
    ) -> Result<u32, KernelStatus> {
        let (blueprint, receipt) = ledger.active_ready_root_runtime_facts(caller)?;
        let index = blueprint.root_index;
        let assembler_role = shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS
            [shared::system_boot::ASSEMBLER_ROOT_INDEX];
        if blueprint.entry_contract != shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID
            || blueprint.role.raw() != assembler_role
            || receipt.generation() != active.generation()
            || receipt.root_index() != index
            || ledger.runtime_root_role(index)? != blueprint.role
        {
            return Err(KernelStatus::OperationDenied);
        }
        if let Some(local) = ledger.runtime_local_source_identity()? {
            if !local.is_system() {
                return Err(KernelStatus::OperationDenied);
            }
            let clients = shared::system_boot::m1_mm_client_contract(true);
            let row = clients
                .get(index as usize)
                .ok_or(KernelStatus::OperationDenied)?;
            if clients
                .iter()
                .filter(|row| row.root_role_id == assembler_role)
                .count()
                != 1
                || row.root_role_id != assembler_role
                || row.endpoint
                    != Some(
                        shared::system_boot::assembler_initial_handles()
                            [shared::system_boot::ASSEMBLER_MEMORY_CLIENT_SLOT as usize],
                    )
                || ![
                    shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_ORDINARY_BEGIN,
                    shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_ORDINARY_QUERY,
                    shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_ORDINARY_CANCEL,
                ]
                .iter()
                .all(|operation| row.operations.contains(operation))
            {
                return Err(KernelStatus::OperationDenied);
            }
        } else if index as usize != shared::system_boot::ASSEMBLER_ROOT_INDEX {
            // The original non-local C4 slice keeps its own approved ordinal roster.
            return Err(KernelStatus::OperationDenied);
        }
        Ok(index)
    }

    /// The sole admitted business caller is this generation's exact Ready assembler root.
    /// Caller selector words never select its incarnation, route, parent or publication.
    unsafe fn authenticate_ordinary_creator_invocation(
        target: *mut Self,
        active: crate::memory_control::ActiveMemoryControlFact,
        current_identity: SealedCaller,
        request: shared::memory_control_ordinary::MemoryControlOrdinaryRequest,
        now: Deadline,
    ) -> Result<StartFact, KernelStatus> {
        use shared::memory_control_ordinary::MemoryControlOrdinaryAction as O;
        use shared::memory_service::MmOrdinaryPhase as Phase;
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let table = lifecycle.process_handle_table(active.start().process)?;
        let cap = *table.resolve(request.reply, HandleType::Reply, REPLY_USE)?;
        let replies = &*core::ptr::addr_of!((*target).replies);
        let (invocation, reply) = replies.binding_for_use(cap.object, active.start().process)?;
        cap.grant
            .permits(REPLY_USE, now, 1, replies.current_revocation(cap.object)?)
            .map_err(map_grant_use_error)?;
        let endpoint = table
            .resolve(
                shared::system_boot::mm_system_memory_endpoint_handle(),
                HandleType::Endpoint,
                canonical_mm_provider_wait_rights(),
            )?
            .object;
        let route = {
            let endpoints = &mut *core::ptr::addr_of_mut!((*target).endpoints);
            let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
            EndpointAuthority::new(endpoints, waits).route(endpoint)?
        };
        validate_formal_provider_endpoint_route(
            ledger,
            shared::system_boot::C3_MM_ROOT_INDEX,
            shared::system_boot::mm_system_memory_endpoint_handle(),
            route,
            active.start().process,
            current_identity,
        )?;
        let invocations = &mut *core::ptr::addr_of_mut!((*target).invocations);
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        let authority = InvocationAuthority::new(invocations, waits);
        if !authority.is_pending(invocation)? {
            return Err(KernelStatus::AlreadyCompleted);
        }
        if reply.deadline.clock_epoch != now.clock_epoch {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        if now.ticks >= reply.deadline.ticks {
            return Err(KernelStatus::DeadlineExceeded);
        }
        if authority.reply_binding(invocation)? != reply {
            return Err(KernelStatus::StalePermit);
        }
        let caller = lifecycle.start_fact(reply.caller)?;
        let assembler_index = Self::ordinary_creator_assembler_root(ledger, active, caller)?;
        let live = authority.request(invocation)?;
        let disposition = authority.bulk_terminal_disposition(invocation)?;
        validate_formal_ordinary_invocation_wait_provenance(
            ledger,
            assembler_index,
            shared::system_boot::C3_MM_ROOT_INDEX,
            lifecycle.sealed_caller(caller.process)?,
            route,
            current_identity,
            endpoint,
            reply,
            authority.call_context(invocation)?,
            authority.audit_binding(invocation)?,
            live,
            authority.expects_reply(invocation)?,
            disposition,
        )?;
        validate_formal_ordinary_invocation_wait_policy(ledger, route, live, disposition)?;
        if live.inline_count != 2 || live.inline[0] == 0 || live.inline[1] != request.launch {
            return Err(KernelStatus::StalePermit);
        }
        if request.action == O::Query {
            if live.operation != shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_ORDINARY_QUERY
                || live.descriptor_word_count != 0
                || live.attachment_count != 0
            {
                return Err(KernelStatus::StalePermit);
            }
            return Ok(caller);
        }
        if live.operation != shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_ORDINARY_BEGIN
            || live.descriptor_word_count != 3
        {
            return Err(KernelStatus::StalePermit);
        }
        let phase =
            Phase::from_raw(live.descriptor_words[0]).ok_or(KernelStatus::InvalidDescriptor)?;
        let valid = match request.action {
            O::Validate => true,
            O::Begin => phase == Phase::Finalize,
            _ => false,
        };
        if !valid
            || live.attachment_count
                != if phase == Phase::SourceMove || phase.is_chunk() {
                    2
                } else {
                    1
                }
            || (phase == Phase::Header
                && (live.descriptor_words[1] != 0
                    || live.descriptor_words[2]
                        != shared::memory_service::MM_ORDINARY_HEADER_BYTES as u64))
            || (phase == Phase::Finalize && live.descriptor_words[1..3] != [0, 0])
            || (phase == Phase::SourceMove && live.descriptor_words[2] != 0)
            || (phase.is_chunk()
                && (live.descriptor_words[2] == 0
                    || live.descriptor_words[1]
                        .checked_add(live.descriptor_words[2])
                        .is_none()))
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let objects = &*core::ptr::addr_of!((*target).objects);
        let (buffer, handle, rights) = if phase.is_chunk() {
            // The original bulk journal selects this actual invocation-owned mapping. The
            // target-input offset is not a provider-window offset: every copied chunk starts
            // at byte zero of this approved original window.
            let (bulk, binding) = objects
                .bulk_binding_for_invocation(invocation)?
                .ok_or(KernelStatus::StalePermit)?;
            if binding.generation() != active.generation()
                || binding.owner() != caller.process
                || binding.owner_space() != caller.address_space
                || binding.provider() != active.start().process
                || binding.provider_space() != active.start().address_space
                || binding.profile_key() != shared::system_boot::ASSEMBLER_ORDINARY_PROFILE_KEY
                || binding.length() != shared::system_boot::ASSEMBLER_ORDINARY_PAGE_COUNT as u64
                    * shared::boot_root::ROOT_PAGE_BYTES
                || binding.mode() != PageShareMode::ReadBorrowed
                || binding.endpoint() != endpoint
                || binding.endpoint_epoch() != route.endpoint_epoch
                || binding.publication() != route.publication
                || disposition != crate::invocation::BulkTerminalDisposition::ReturnOnAnyTerminal
                || live.descriptor_words[2] > binding.length()
            {
                return Err(KernelStatus::StalePermit);
            }
            let (bulk_handle, bulk_rights) =
                crate::capability::exact_borrowed_request_attachment(table, invocation, bulk)?;
            if bulk_rights != BUFFER_READ {
                return Err(KernelStatus::StalePermit);
            }
            let cap = *table.resolve(bulk_handle, HandleType::Buffer, BUFFER_READ)?;
            if cap.grant.bounds.operation_budget_ceiling != 1
                || cap.grant.bounds.delegation_depth != 0
            {
                return Err(KernelStatus::StalePermit);
            }
            cap.grant
                .permits(BUFFER_READ, now, 1, objects.current_revocation(bulk)?)
                .map_err(map_grant_use_error)?;
            let observed = objects.describe_local_bulk_buffer(
                bulk,
                active.start().process,
                active.start().address_space,
            )?;
            if observed.length() != binding.length()
                || observed.access() != shared::kernel_abi::BUFFER_RIGHT_READ
            {
                return Err(KernelStatus::StalePermit);
            }
            crate::capability::borrowed_request_attachment_excluding(table, invocation, bulk)?
        } else {
            if objects.bulk_binding_for_invocation(invocation)?.is_some()
                || disposition != crate::invocation::BulkTerminalDisposition::NoBulk
            {
                return Err(KernelStatus::StalePermit);
            }
            // Receive has already moved any Source. This structural check cannot undo Move.
            if phase==Phase::SourceMove {
                crate::capability::borrowed_control_request_attachment(table,invocation)?
            }else{crate::capability::borrowed_request_attachment(table, invocation)?}
        };
        if rights != BUFFER_READ {
            return Err(KernelStatus::StalePermit);
        }
        let control_cap = *table.resolve(handle, HandleType::Buffer, BUFFER_READ)?;
        if control_cap.grant.bounds.operation_budget_ceiling != 0
            || control_cap.grant.bounds.delegation_depth != 0
        {
            return Err(KernelStatus::StalePermit);
        }
        let objects = &*core::ptr::addr_of!((*target).objects);
        control_cap
            .grant
            .permits(BUFFER_READ, now, 0, objects.current_revocation(buffer)?)
            .map_err(map_grant_use_error)?;
        if objects.buffer_len(buffer)? != shared::memory_service::MM_ORDINARY_HEADER_BYTES {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut bytes = [0; shared::memory_service::MM_ORDINARY_HEADER_BYTES];
        objects.read_buffer_exact(buffer, &mut bytes)?;
        let header = shared::memory_service::MmOrdinaryHeader::decode(&bytes)
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        let chunk_bound = match phase {
            Phase::CatalogChunk => Some(header.catalog_bytes),
            Phase::RecordChunk => Some(header.record_bytes),
            Phase::SourceChunk => Some(header.source_bytes),
            Phase::PackageChunk => Some(header.package_bytes),
            Phase::StartupChunk => Some(header.startup_bytes),
            _ => None,
        };
        if chunk_bound.is_some_and(|limit| {
            live.descriptor_words[1]
                .checked_add(live.descriptor_words[2])
                .is_none_or(|end| end > limit)
        }) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if header.caller_local_la != request.caller_local_la
            || header.assembly_revision != request.assembly_revision
            || header.package_instance != request.package_instance
            || Deadline::new(header.outer_end.ticks, header.outer_end.clock_epoch) != reply.deadline
        {
            return Err(KernelStatus::StalePermit);
        }
        let control = &*core::ptr::addr_of!((*target).memory_control);
        control.preflight_ordinary_creator_header(
            lifecycle,
            active,
            caller.process,
            crate::lifecycle::LaunchOperationId::new(request.launch)
                .ok_or(KernelStatus::InvalidDescriptor)?,
            header,
            now,
        )?;
        Ok(caller)
    }

    /// Retire the two original HS terminal records before the retained creator can be forgotten.
    /// Unknown ACK keeps the original requests, and HS's existing forget barrier makes replay safe.
    unsafe fn acknowledge_retained_ordinary_stack_hs(
        target: *mut Self, active: crate::memory_control::ActiveMemoryControlFact, key: u64,
    ) -> Result<(), KernelStatus> {
        use shared::workspace_memory_gateway::WorkspaceMemoryAction;
        let control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
        if control.retained_ordinary_initial_stack_pending(active, key)?.is_none() {
            return Ok(());
        }
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let Some((preserve, virtual_request)) = control.ordinary_initial_stack_ack_requests(
            lifecycle, active, key)? else { return Ok(()); };
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let boot = &mut *core::ptr::addr_of_mut!((*target).boot);
        let preserve_receipt = boot.exchange_ordinary_initial_stack_cleanup(
            ledger, WorkspaceMemoryAction::Acknowledge, preserve)
            .map_err(ordinary_stack_exchange_failure_status)?;
        let virtual_receipt = boot.exchange_ordinary_initial_stack_cleanup(
            ledger, WorkspaceMemoryAction::Acknowledge, virtual_request)
            .map_err(ordinary_stack_exchange_failure_status)?;
        control.commit_ordinary_initial_stack_ack(active, key, preserve_receipt, virtual_receipt)
            .map_err(|(status, _preserve, _virtual)| status)
    }

    /// Drive the same retained cancellation for explicit Cancel, expired/dead issuer Query,
    /// and generation MM death. Cleanup has original custody, never fresh launch authority.
    pub(super) unsafe fn progress_retained_ordinary_creator_cancel(
        target: *mut Self, active: crate::memory_control::ActiveMemoryControlFact, key: u64,
    ) -> Result<crate::lifecycle::RetainedOrdinaryCreatorObservation, KernelStatus> {
        use crate::memory_control::initial_stack::OrdinaryInitialStackCleanupStep;
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let fault = &mut *core::ptr::addr_of_mut!((*target).fault);
        let resident = &mut *core::ptr::addr_of_mut!((*target).resident);
        if resident.initialized_generation() != Some(active.generation()) {
            return Err(KernelStatus::StalePermit);
        }
        let resident = resident.authority_mut()?;
        let boot = &mut *core::ptr::addr_of_mut!((*target).boot);
        let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
        control.mark_retained_ordinary_creator_closing(active, key)?;
        if let Some(space) = control.query_retained_ordinary_creator(lifecycle, active, key)?.address_space {
            let object = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation)
                .ok_or(KernelStatus::StalePermit)?;
            lifecycle.close_ordinary_creator_mm_handle(active.start().process, object,
                &mut super::ordinary_create::FormalOrdinaryObjects { objects, control })?;
        }
        if control.retained_ordinary_initial_stack_pending(active, key)? == Some(true) {
            // The old singleton Stack preparation has no published Output view and
            // cannot coexist with typed Output install. Close only those uninstalled
            // owners before its existing unmapped-token abort path.
            for _ in 0..crate::lifecycle::MAX_LAYOUT_MAPPINGS {
                let Some((slot, id, owner)) = control.next_retained_ordinary_output(lifecycle, objects, active, key)?
                else { break; };
                boot.close_retained_ordinary_output(ledger, active, control, objects, resident,
                    key, slot, id, owner, false).map_err(ordinary_stack_exchange_failure_status)?;
                control.retire_retained_ordinary_output(lifecycle, objects, active, key, slot, id)?;
            }
            control.begin_ordinary_initial_stack_abort(lifecycle, fault, resident, active, key)?;
            // At most two retained transactions: discover, terminate, acknowledge each.
            // Every uncertain exchange returns immediately with that exact phase retained.
            for _ in 0..7 {
                match control.ordinary_initial_stack_cleanup_step(active, key)? {
                    OrdinaryInitialStackCleanupStep::Transaction { action, request } => {
                        let receipt = boot.exchange_ordinary_initial_stack_cleanup(ledger, action, request)
                            .map_err(ordinary_stack_exchange_failure_status)?;
                        control.commit_ordinary_initial_stack_cleanup_step(active, key, receipt)
                            .map_err(|(status, _receipt)| status)?;
                    }
                    OrdinaryInitialStackCleanupStep::LocalReady => {
                        control.finish_ordinary_initial_stack_abort(lifecycle, fault, resident, active, key)?;
                        return control.query_retained_ordinary_creator(lifecycle, active, key);
                    }
                }
            }
            return Err(KernelStatus::WouldBlock);
        }
        if control.next_retained_ordinary_output(lifecycle, objects, active, key)?.is_some()
            || control.next_retained_ordinary_private(active, key)?.is_some() {
            // Closing only revokes new proofs. Original D130 removes all PTEs and
            // attachments before any Cache Release can free their backing.
            control.detach_retained_ordinary_creator_with_outputs(lifecycle, objects, active, key, fault, resident)?;
        } else {
            match control.cancel_retained_building_ordinary_creator(lifecycle, active, key, fault, resident) {
                Ok(observed) => {
                    Self::acknowledge_retained_ordinary_stack_hs(target, active, key)?;
                    return Ok(observed);
                }
                Err(KernelStatus::WouldBlock) => {}
                Err(status) => return Err(status),
            }
        }
        // Whole-AS detach precedes every Private Preserve Release. Locally held
        // Reserved/uninstalled pages close here; Detached pages stay on D130.
        for slot in 0..crate::lifecycle::MAX_LAYOUT_MAPPINGS {
            let is_private = matches!(control.retained_ordinary_creator_lease_mut(active, key)?
                .initial_backings[slot], Some(crate::memory_control::ordinary_private::OrdinaryInitialBacking::Private(_)));
            if is_private {
                control.begin_retained_ordinary_private_close(lifecycle, resident, active, key, slot)?;
            }
        }
        // The single original D130 cursor chooses the next page, including when
        // several Output objects' RP slots are interleaved. No per-Output cursor.
        for _ in 0..crate::fault::PRODUCTION_RESIDENT_PAGES {
            let lease = control.retained_ordinary_creator_lease_mut(active, key)?;
            let Some(request) = lifecycle.next_ordinary_creator_scrub(lease, resident)? else { break; };
            let teardown = lifecycle.ordinary_creator_detached_key(lease)?;
            let private_slot = lifecycle.ordinary_creator_private_release_slot(lease, resident, request.page())?;
            if let Some(id) = resident.detached_ordinary_output_id(teardown, request.page())? {
                let slot = lease.ordinary_outputs().find_map(|(slot, binding)| (binding.id == id).then_some(slot))
                    .ok_or(KernelStatus::StalePermit)?;
                let owner = objects.ordinary_output_creation(id)?.owner;
                lifecycle.validate_ordinary_output_cleanup_owner(lease, key, owner)?;
                boot.close_retained_ordinary_output(ledger, active, control, objects, resident,
                    key, slot, id, owner, true).map_err(ordinary_stack_exchange_failure_status)?;
                let released = objects.released_ordinary_output(id, owner)?;
                let lease = control.retained_ordinary_creator_lease_mut(active, key)?;
                lifecycle.commit_ordinary_output_cache_release(lease, resident, request.page(), &released)?;
            } else if let Some(slot) = private_slot {
                // At most Observe and Release. The original phase/request survives
                // an uncertain reply; ACK is blocked while this page is Detached.
                for _ in 0..3 {
                    if control.retained_ordinary_creator_lease_mut(active, key)?
                        .ordinary_private_preserve_released(slot).is_ok() { break; }
                    let crate::memory_control::ordinary_private::OrdinaryPrivateCleanupStep::Transaction { action, request } =
                        control.ordinary_private_cleanup_step(resident, active, key, slot)?
                        else { return Err(KernelStatus::WrongState); };
                    let receipt = boot.exchange_ordinary_initial_stack_cleanup(ledger, action, request)
                        .map_err(ordinary_stack_exchange_failure_status)?;
                    control.commit_ordinary_private_cleanup_step(resident, active, key, slot, receipt)
                        .map_err(|(status, _receipt)| status)?;
                }
                let lease = control.retained_ordinary_creator_lease_mut(active, key)?;
                let released = lease.ordinary_private_preserve_released(slot)?;
                lifecycle.commit_ordinary_private_preserve_release(lease, resident, request.page(), &released)?;
            } else {
                let release = control.ordinary_initial_stack_release(lifecycle, resident, active, key)?;
                let receipt = boot.release_ordinary_initial_stack(ledger, release)
                    .map_err(ordinary_stack_exchange_failure_status)?;
                let lease = control.retained_ordinary_creator_lease_mut(active, key)?;
                lifecycle.commit_ordinary_initial_stack_release(lease, resident, receipt)
                    .map_err(|(status, _receipt)| status)?;
            }
        }
        let lease = control.retained_ordinary_creator_lease_mut(active, key)?;
        if lifecycle.next_ordinary_creator_scrub(lease, resident)?.is_some() {
            return Err(KernelStatus::WouldBlock);
        }
        for _ in 0..crate::lifecycle::MAX_LAYOUT_MAPPINGS {
            let Some((slot, id, owner)) = control.next_retained_ordinary_output(lifecycle, objects, active, key)?
            else { break; };
            // Every detached Output page is now CacheClosed. The original owner
            // performs Cache ACK, Virtual Release/ACK, then may finally retire.
            boot.close_retained_ordinary_output(ledger, active, control, objects, resident,
                key, slot, id, owner, false).map_err(ordinary_stack_exchange_failure_status)?;
            control.retire_retained_ordinary_output(lifecycle, objects, active, key, slot, id)?;
        }
        // All original D130 pages have now closed; terminal Preserve/Virtual
        // ACK may retire the same Private identities and release canonical slots.
        for _ in 0..crate::lifecycle::MAX_LAYOUT_MAPPINGS {
            let Some(slot) = control.next_retained_ordinary_private(active, key)? else { break; };
            control.begin_retained_ordinary_private_close(lifecycle, resident, active, key, slot)?;
            let mut finished = false;
            for _ in 0..7 {
                match control.ordinary_private_cleanup_step(resident, active, key, slot)? {
                    crate::memory_control::ordinary_private::OrdinaryPrivateCleanupStep::Transaction {action,request} => {
                        let receipt = boot.exchange_ordinary_initial_stack_cleanup(ledger, action, request)
                            .map_err(ordinary_stack_exchange_failure_status)?;
                        control.commit_ordinary_private_cleanup_step(resident, active, key, slot, receipt)
                            .map_err(|(status, _receipt)| status)?;
                    }
                    crate::memory_control::ordinary_private::OrdinaryPrivateCleanupStep::LocalReady => {
                        control.finish_retained_ordinary_private_close(resident, active, key, slot)?;
                        finished = true;
                        break;
                    }
                }
            }
            if !finished { return Err(KernelStatus::WouldBlock); }
        }
        let observed = control.cancel_retained_building_ordinary_creator(lifecycle, active, key, fault, resident)?;
        Self::acknowledge_retained_ordinary_stack_hs(target, active, key)?;
        Ok(observed)
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_ordinary_creator_memory_control(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> TrapResultWords {
        let result =
            Self::dispatch_ordinary_creator_memory_control_inner(target, execution, request, now);
        match result {
            Ok(w) => TrapResultWords {
                words: [KernelStatus::Success as u64, w[0], w[1], w[2]],
            },
            Err(status) => TrapResultWords {
                words: [status as u64, 0, 0, 0],
            },
        }
    }

    #[cfg(target_arch = "riscv64")]
    unsafe fn dispatch_ordinary_creator_memory_control_inner(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> Result<[u64; 3], KernelStatus>
    {
        use shared::memory_control_ordinary::MemoryControlOrdinaryAction as O;
        let (current, _, identity) =
            validate_formal_current_active_mm_service_trap(target, execution)?;
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let (active, decoded) = {
            let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
            let control = &*core::ptr::addr_of!((*target).memory_control);
            let objects = &*core::ptr::addr_of!((*target).objects);
            control.preflight_ordinary_creator_request(
                lifecycle.start_fact(current.process())?,
                lifecycle.process_handle_table(current.process())?,
                objects,
                request,
                now,
                |fact| ledger.validate_active_memory_control(fact),
            )?
        };
        let decoded = match decoded {
            shared::memory_control_ordinary::MemoryControlOrdinaryDescriptor::Selectors(selectors) => selectors,
            creating => return Self::dispatch_ordinary_creating(target, execution, request, active, creating),
        };
        let caller = if decoded.reply == RawHandle::INVALID {
            None
        } else {
            Some(Self::authenticate_ordinary_creator_invocation(
                target, active, identity, decoded, now,
            )?)
        };
        let control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let key = match decoded.action {
            O::Validate => control.validate_retained_ordinary_creator(
                lifecycle,
                active,
                caller.ok_or(KernelStatus::StalePermit)?.process,
                decoded.caller_local_la,
                crate::lifecycle::LaunchOperationId::new(decoded.launch)
                    .ok_or(KernelStatus::InvalidDescriptor)?,
                now,
            )?,
            O::Begin => {
                return control
                    .begin_retained_ordinary_creator(
                        lifecycle,
                        active,
                        decoded.creator_key,
                        caller.ok_or(KernelStatus::StalePermit)?.process,
                        decoded.caller_local_la,
                        crate::lifecycle::LaunchOperationId::new(decoded.launch)
                            .ok_or(KernelStatus::InvalidDescriptor)?,
                        now,
                    )
                    .and_then(|v| v.wire().words())
            }
            O::Query if decoded.creator_key == 0 => control.lookup_retained_ordinary_creator(
                active,
                caller.ok_or(KernelStatus::StalePermit)?,
                decoded.caller_local_la,
                crate::lifecycle::LaunchOperationId::new(decoded.launch)
                    .ok_or(KernelStatus::InvalidDescriptor)?,
                crate::lifecycle::AssemblyRevision::new(decoded.assembly_revision)
                    .ok_or(KernelStatus::InvalidDescriptor)?,
                crate::lifecycle::PackageInstanceId::new(decoded.package_instance)
                    .ok_or(KernelStatus::InvalidDescriptor)?,
            )?,
            O::Query => {
                if control.retained_ordinary_creator_requires_cancel(
                    lifecycle, active, decoded.creator_key, now)? {
                    return Self::progress_retained_ordinary_creator_cancel(target, active,
                        decoded.creator_key).and_then(|value| value.wire().words());
                }
                decoded.creator_key
            }
            O::Cancel => {
                return Self::progress_retained_ordinary_creator_cancel(target, active,
                    decoded.creator_key).and_then(|value| value.wire().words());
            }
            O::Acknowledge => {
                Self::acknowledge_retained_ordinary_stack_hs(target, active, decoded.creator_key)?;
                let control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
                control.acknowledge_retained_ordinary_creator(active, decoded.creator_key)?;
                decoded.creator_key
            }
        };
        control
            .query_retained_ordinary_creator(lifecycle, active, key)
            .and_then(|v| v.wire().words())
    }
}
