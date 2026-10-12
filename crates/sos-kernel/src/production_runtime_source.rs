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
