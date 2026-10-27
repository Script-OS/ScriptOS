//! Ordinary providers reuse the same Endpoint/Invocation/Reply/Wait owners as seeds.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct OrdinaryProviderFacts {
    pub(super) start: StartFact,
    pub(super) identity: SealedCaller,
    pub(super) handle: RawHandle,
    pub(super) endpoint: ObjectRef,
    pub(super) route: EndpointRoute,
}

impl<PUB> ProductionRuntimeAuthority<PUB>
where PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS> {
    pub(super) unsafe fn ordinary_provider_facts(target: *mut Self,
        start: StartFact, endpoint: ObjectRef,
    ) -> Result<OrdinaryProviderFacts, KernelStatus> {
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let generation = ledger.active_runtime_generation()?;
        if !Self::preflight_ordinary_system_execution_start(target, &start, generation, None)? {
            return Err(KernelStatus::OperationDenied);
        }
        let life = &*core::ptr::addr_of!((*target).lifecycle);
        if life.start_fact(start.process)? != start { return Err(KernelStatus::StalePermit); }
        let identity = life.sealed_caller(start.process)?;
        let (birth, _) = life.ordinary_live_namespace_birth(start.process, start.lifecycle_epoch)?
            .ok_or(KernelStatus::StalePermit)?;
        let table = life.process_handle_table(start.process)?;
        let (handle, cap) = table.unique_occupied_handle_for_object(endpoint)?
            .ok_or(KernelStatus::StalePermit)?;
        let slot = handle.decode().ok_or(KernelStatus::StalePermit)?.slot;
        let spec = (0..birth.plan.extra_count()).filter_map(|index| birth.plan.extra(index))
            .find(|spec| spec.slot == slot).ok_or(KernelStatus::OperationDenied)?;
        if spec.kind != HandleType::Endpoint
            || spec.rights & shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE == 0
            || cap.grant.bounds.rights != Rights::from_bits(spec.rights)
            || cap.is_borrowed() || cap.is_coordinator_pinned() {
            return Err(KernelStatus::OperationDenied);
        }
        let route = EndpointAuthority::new(&mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).waits)).route(endpoint)?;
        if route.provider != start.process || !route.publication.is_well_formed()
            || route.publication.package_instance_id != [identity.package_instance.raw(), 0]
            || route.publication.workspace_id != [identity.workspace.workspace.raw(), 0]
            || route.endpoint_epoch == 0 { return Err(KernelStatus::StalePermit); }
        Ok(OrdinaryProviderFacts { start, identity, handle, endpoint, route })
    }

    pub(super) unsafe fn current_ordinary_provider(target: *mut Self,
        execution: &FormalFirstVuExecution, endpoint_handle: RawHandle,
    ) -> Result<Option<OrdinaryProviderFacts>, KernelStatus> {
        let life = &*core::ptr::addr_of!((*target).lifecycle);
        let start = life.start_fact(execution.process())?;
        if !matches!(start.context.subject, ExecutionSubject::System { .. }) { return Ok(None); }
        if Self::validate_formal_current_content_execution(target, execution)? != start {
            return Err(KernelStatus::StalePermit);
        }
        let cap = life.process_handle_table(start.process)?.resolve(endpoint_handle,
            HandleType::Endpoint, ENDPOINT_RECEIVE)?;
        let facts = Self::ordinary_provider_facts(target, start, cap.object)?;
        if facts.handle != endpoint_handle { return Err(KernelStatus::StalePermit); }
        Ok(Some(facts))
    }

    pub(super) unsafe fn validate_ordinary_provider_call(target: *mut Self,
        facts: OrdinaryProviderFacts, invocation: ObjectRef,
    ) -> Result<(), KernelStatus> {
        use crate::invocation::InvocationCallerIdentity;
        let life = &*core::ptr::addr_of!((*target).lifecycle);
        let authority = InvocationAuthority::new(&mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).waits));
        if matches!(authority.call_context(invocation)?.current_sender,
            InvocationCallerIdentity::Peer(_)) {
            Self::validate_terminal_peer_provider_call(target, facts, invocation)?;
            return Ok(());
        }
        let reply = authority.reply_binding(invocation)?;
        let context = authority.call_context(invocation)?;
        let audit = authority.audit_binding(invocation)?;
        let request = authority.request(invocation)?;
        let caller = context.current_sender.local().ok_or(KernelStatus::OperationDenied)?;
        if life.sealed_caller(caller.process)? != caller
            || context.origin.local() != Some(caller) || context.charge_owner.local() != Some(caller)
            || context.delegation.depth != 0 || context.delegation.parent_call.is_some()
            || reply.caller != Some(caller.process) || reply.call != context.call
            || reply.deadline != context.deadline
            || reply.authority.endpoint != facts.endpoint
            || reply.authority.provider != facts.start.process
            || reply.authority.endpoint_epoch != facts.route.endpoint_epoch
            || audit.provider_identity.local() != Some(facts.identity)
            || audit.provider_package_instance_id != facts.route.publication.package_instance_id
            || audit.provider_workspace_id != facts.route.publication.workspace_id
            || audit.interface_id != facts.route.publication.interface_id
            || audit.interface_revision != facts.route.publication.interface_revision
            || audit.operation_set_id != facts.route.publication.operation_set_id
            || audit.invocation_policy_id != facts.route.publication.invocation_policy_id
            || audit.policy_set_digest != facts.route.policy_set_digest
            || audit.mode != InvokeMode::Start || !authority.expects_reply(invocation)? {
            return Err(KernelStatus::StalePermit);
        }
        validate_formal_ordinary_invocation_wait_policy(
            &*core::ptr::addr_of!((*target).boot_generation), facts.route, request,
            authority.bulk_terminal_disposition(invocation)?)
    }

    /// The only ordinary SYSTEM provider which accepts a protected peer call is the exact
    /// machine-selected Terminal export. Rejoin its signed source row, current ordinary start,
    /// published Endpoint, authenticated Assembler peer and retained channel request each time.
    pub(super) unsafe fn validate_terminal_peer_provider_call(target: *mut Self,
        facts: OrdinaryProviderFacts, invocation: ObjectRef,
    ) -> Result<shared::terminal_service::Request, KernelStatus> {
        use crate::invocation::{InvocationCallerIdentity, InvocationProviderIdentity};
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let life = &*core::ptr::addr_of!((*target).lifecycle);
        let profile = ledger.runtime_ordinary_peer_export()?;
        let exact = life.ordinary_peer_provider_start(
            profile.source_object_id, profile.instance,
            shared::terminal_service::TERMINAL_ENTRY_CONTRACT_ID, profile.provider_slot,
        )?.ok_or(KernelStatus::StalePermit)?;
        if exact != facts.start { return Err(KernelStatus::StalePermit); }
        let (birth, _) = life.ordinary_live_namespace_birth(
            facts.start.process, facts.start.lifecycle_epoch,
        )?.ok_or(KernelStatus::StalePermit)?;
        if birth.checked_target != Some((profile.source_object_id, profile.instance))
            || facts.handle.decode().is_none_or(|parts| parts.slot != profile.provider_slot)
            || facts.route.provider != facts.start.process
            || facts.route.publication.interface_id != profile.interface_id
            || facts.route.publication.interface_revision != profile.interface_revision
            || facts.route.publication.operation_set_id != profile.operation_set_id
        { return Err(KernelStatus::StalePermit); }
        let authority = InvocationAuthority::new(
            &mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).waits),
        );
        let context = authority.call_context(invocation)?;
        let reply = authority.reply_binding(invocation)?;
        let audit = authority.audit_binding(invocation)?;
        let request = authority.request(invocation)?;
        let peer = match (context.origin, context.current_sender) {
            (InvocationCallerIdentity::Peer(origin), InvocationCallerIdentity::Peer(current))
                if origin == current => origin,
            _ => return Err(KernelStatus::OperationDenied),
        };
        if peer.subject_kind != shared::kernel_abi::ReceivedSubjectKind::BootRoot
            || peer.issuer_kind != shared::kernel_abi::ReceivedIssuerKind::BootServiceSet
            || peer.subject_role != ledger.runtime_root_role(
                shared::system_boot::ASSEMBLER_ROOT_INDEX as u32,
            )?.raw()
            || context.peer_source.is_some()
            || context.charge_owner != context.origin
            || context.caller_table.is_some()
            || context.delegation.depth != 0 || context.delegation.parent_call.is_some()
            || reply.caller.is_some() || reply.call != context.call
            || reply.deadline != context.deadline
            || reply.authority.provider != facts.start.process
            || reply.authority.endpoint != facts.endpoint
            || reply.authority.endpoint_epoch != facts.route.endpoint_epoch
            || !authority.expects_reply(invocation)?
            || audit.provider_identity != InvocationProviderIdentity::Local(facts.identity)
            || audit.provider_package_instance_id != facts.route.publication.package_instance_id
            || audit.provider_workspace_id != facts.route.publication.workspace_id
            || audit.interface_id != profile.interface_id
            || audit.interface_revision != profile.interface_revision
            || audit.operation_set_id != profile.operation_set_id
            || audit.invocation_policy_id != facts.route.publication.invocation_policy_id
            || audit.policy_set_digest != facts.route.policy_set_digest
            || audit.mode != InvokeMode::Start
        { return Err(KernelStatus::OperationDenied); }
        let terminal_request = shared::terminal_service::Request::from_words(
            request.operation, request.inline_count, request.inline,
            request.descriptor_word_count,
            &request.descriptor_words[..request.descriptor_word_count as usize],
        ).ok_or(KernelStatus::InvalidDescriptor)?;
        let copied = matches!(terminal_request,
            shared::terminal_service::Request::ReadInput { .. }
                | shared::terminal_service::Request::WriteOutput { .. });
        if request.expected_interface_revision != profile.interface_revision
            || (request.attachment_count == 1) != copied
        { return Err(KernelStatus::InvalidDescriptor); }
        let generation = ledger.active_runtime_generation()?;
        let boot = &mut *core::ptr::addr_of_mut!((*target).boot);
        let (binding, retained, submitted) = boot.local_workspace_peer_call()
            .ok_or(KernelStatus::StalePermit)?;
        if retained != Ok(invocation) || submitted { return Err(KernelStatus::StalePermit); }
        let matches_wire = boot.with_local_workspace_request(generation, |wire| {
            Ok(wire.binding == binding
                && wire.binding.export_id == profile.export_id
                && wire.binding.export_generation
                    == ((facts.endpoint.generation as u64) << 32 | facts.endpoint.slot as u64)
                && wire.interface_id == profile.interface_id
                && wire.interface_revision == profile.interface_revision
                && wire.origin == peer
                && wire.call_slot == context.call.slot
                && wire.call_generation == context.call.generation
                && wire.operation == request.operation
                && wire.inline_count == request.inline_count
                && wire.inline_words == request.inline
                && wire.descriptor_word_count == request.descriptor_word_count
                && wire.descriptor_words[..wire.descriptor_word_count as usize]
                    == request.descriptor_words[..request.descriptor_word_count as usize]
                && wire.caller_source.is_none()
                && match (terminal_request, wire.copy) {
                    (shared::terminal_service::Request::ReadInput { maximum, .. },
                        shared::local_workspace_channel::BorrowCopy::Output { bytes }) => bytes as u64 <= maximum,
                    (shared::terminal_service::Request::WriteOutput { bytes, .. },
                        shared::local_workspace_channel::BorrowCopy::Input { bytes: copied }) => copied as u64 == bytes,
                    (_, shared::local_workspace_channel::BorrowCopy::None) => true,
                    _ => false,
                })
        })?.ok_or(KernelStatus::StalePermit)?;
        if !matches_wire { return Err(KernelStatus::StalePermit); }
        validate_formal_ordinary_invocation_wait_policy(
            ledger, facts.route, request, authority.bulk_terminal_disposition(invocation)?,
        )?;
        Ok(terminal_request)
    }

    pub(super) unsafe fn try_preflight_ordinary_provider_start(target: *mut Self,
        execution: &FormalFirstVuExecution, request: CapInvokeRequest, now: Deadline,
        audit_failure: &mut Option<crate::invocation::AuditCapacityFailure>,
        output: *mut PreparedFormalOrdinaryInvokeStart,
    ) -> Result<bool, KernelStatus> {
        if request.target.decode().is_none_or(|p| p.kind != HandleType::Endpoint) { return Ok(false); }
        let life = &*core::ptr::addr_of!((*target).lifecycle);
        let caller_start = life.start_fact(execution.process())?;
        let caller = life.sealed_caller(execution.process())?;
        let table = life.process_handle_table(caller_start.process)?;
        let cap = table.resolve(request.target, HandleType::Endpoint, ENDPOINT_INVOKE)?;
        let route = EndpointAuthority::new(&mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).waits)).route(cap.object)?;
        let provider_start = life.start_fact(route.provider)?;
        if !matches!(provider_start.context.subject, ExecutionSubject::System { .. }) { return Ok(false); }
        let facts = Self::ordinary_provider_facts(target, provider_start, cap.object)?;
        let caller_lineage = match caller_start.context.subject {
            ExecutionSubject::System { .. } | ExecutionSubject::User { .. } => {
                if Self::validate_formal_current_content_execution(target, execution)? != caller_start {
                    return Err(KernelStatus::StalePermit);
                }
                FormalOrdinaryInvocationCallerLineage::Content
            }
            ExecutionSubject::BootRoot { .. } => {
                let (current, is_mm) = Self::validate_formal_current_active_root_trap(target)?;
                if is_mm || !formal_peer_execution_matches(&current, execution) {
                    return Err(KernelStatus::OperationDenied);
                }
                let (_, receipt) = (&*core::ptr::addr_of!((*target).boot_generation))
                    .active_started_root_runtime_facts(caller_start)?;
                FormalOrdinaryInvocationCallerLineage::BootRoot(receipt.root_index())
            }
            _ => return Err(KernelStatus::OperationDenied),
        };
        let identities = FormalOrdinaryInvokeIdentities { caller, provider: facts.identity };
        let dispatch = InvokeStartRequest { caller: caller_start.process, endpoint: request.target,
            request: invocation_request_from_cap(request, route.publication.interface_revision),
            descriptor: request.descriptor,
            deadline: Deadline::new(request.deadline.ticks, request.deadline.clock_epoch),
            invocation_revocation: minted_revocation(now) };
        let life = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let (caller_table, provider_table) = life.live_tables_mut(caller_start.process, provider_start.process)?;
        let mut ipc = IpcAuthority::new(&mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).replies), &mut *core::ptr::addr_of_mut!((*target).waits));
        let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        ipc.prepare_invoke_start_bulk_into(caller_table, &mut InvocationPeerTable::Distinct(provider_table),
            objects, ledger, &identities, dispatch, now, audit_failure, core::ptr::addr_of_mut!((*output).prepared))?;
        core::ptr::addr_of_mut!((*output).bulk).write(MaybeUninit::uninit());
        core::ptr::addr_of_mut!((*output).has_bulk).write(false);
        core::ptr::addr_of_mut!((*output).caller_start).write(caller_start);
        core::ptr::addr_of_mut!((*output).provider_start).write(provider_start);
        core::ptr::addr_of_mut!((*output).identities).write(identities);
        core::ptr::addr_of_mut!((*output).caller_lineage).write(caller_lineage);
        core::ptr::addr_of_mut!((*output).namespace_read_source).write(None);
        core::ptr::addr_of_mut!((*output).ordinary_start_permit).write(None);
        Ok(true)
    }

    pub(super) unsafe fn try_preflight_ordinary_provider_receive(target: *mut Self,
        execution: &FormalFirstVuExecution, request: CapInvokeRequest, now: Deadline,
        output: *mut PreparedFormalActiveProviderReceive,
    ) -> Result<bool, KernelStatus> {
        let Some(facts) = Self::current_ordinary_provider(target, execution, request.target)? else { return Ok(false); };
        if request.control.operation() != ENDPOINT_OPERATION_RECEIVE || request.control.mode() != InvokeMode::Receive
            || request.control.inline_count() != 2 || request.control.attachment_count() != 0
            || request.descriptor != RawHandle::INVALID || !request.deadline.is_well_formed()
            || request.inline_words[0] == 0
            || !(RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES as u64..=RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64).contains(&request.inline_words[1])
            || request.inline_words[0].checked_add(request.inline_words[1]).is_none() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let life = &*core::ptr::addr_of!((*target).lifecycle);
        let table = life.process_handle_table(facts.start.process)?;
        let revocation = minted_revocation(now);
        let mut ipc = IpcAuthority::new(&mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).replies), &mut *core::ptr::addr_of_mut!((*target).waits));
        let slot = PreparedFormalActiveProviderReceive::prepared_slot(output);
        ipc.prepare_bounded_receive_into::<_, MAX_HANDLES_PER_PROCESS, 4, 6>(table,
            &*core::ptr::addr_of!((*target).objects), request.target, facts.start.process, now, revocation, slot)?;
        drop(ipc);
        let encoded_len = if let Some(bytes) = (*slot).encoded_envelope() {
            let e = ReceivedInvocationEnvelope::decode(bytes)?;
            Self::validate_ordinary_provider_call(target, facts,
                ObjectRef::new(HandleType::Invocation, e.call_slot, e.call_generation).ok_or(KernelStatus::StalePermit)?)?;
            if bytes.len() > request.inline_words[1] as usize { return Err(KernelStatus::InvalidUserBuffer); }
            bytes.len()
        } else { 0 };
        core::ptr::addr_of_mut!((*output).bulk_terminal).write(MaybeUninit::uninit());
        core::ptr::addr_of_mut!((*output).has_bulk_terminal).write(false);
        core::ptr::addr_of_mut!((*output).current_process).write(execution.process());
        core::ptr::addr_of_mut!((*output).current_execution_thread).write(execution.thread());
        core::ptr::addr_of_mut!((*output).current_address_space).write(facts.start.address_space);
        core::ptr::addr_of_mut!((*output).current_address_space_satp).write(execution.address_space_satp());
        core::ptr::addr_of_mut!((*output).current_lifecycle_epoch).write(facts.start.lifecycle_epoch);
        core::ptr::addr_of_mut!((*output).current_frame).write(execution.frame());
        core::ptr::addr_of_mut!((*output).current_kernel_stack_top).write(execution.kernel_stack_top());
        core::ptr::addr_of_mut!((*output).generation).write((&*core::ptr::addr_of!((*target).boot_generation)).active_runtime_generation()?);
        core::ptr::addr_of_mut!((*output).provider_root_index).write(None);
        core::ptr::addr_of_mut!((*output).current_table_snapshot).write(table.snapshot_id());
        core::ptr::addr_of_mut!((*output).canonical_provider_endpoint).write(facts.endpoint);
        core::ptr::addr_of_mut!((*output).route).write(facts.route);
        core::ptr::addr_of_mut!((*output).endpoint_handle).write(facts.handle);
        core::ptr::addr_of_mut!((*output).reply_revocation).write(revocation);
        core::ptr::addr_of_mut!((*output).now).write(now);
        core::ptr::addr_of_mut!((*output).local_va).write(request.inline_words[0]);
        core::ptr::addr_of_mut!((*output).encoded_len).write(encoded_len);
        Ok(true)
    }

    pub(super) unsafe fn revalidate_ordinary_provider_receive(target: *mut Self,
        execution: &FormalFirstVuExecution, table: &HandleTable<MAX_HANDLES_PER_PROCESS>,
        prepared: &PreparedFormalActiveProviderReceive,
    ) -> Result<(), KernelStatus> {
        let facts = Self::current_ordinary_provider(target, execution, prepared.endpoint_handle)?
            .ok_or(KernelStatus::OperationDenied)?;
        if facts.endpoint != prepared.canonical_provider_endpoint || facts.route != prepared.route
            || table.snapshot_id() != prepared.current_table_snapshot { return Err(KernelStatus::StalePermit); }
        let mut ipc = IpcAuthority::new(&mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).replies), &mut *core::ptr::addr_of_mut!((*target).waits));
        ipc.revalidate_bounded_receive(table, &*core::ptr::addr_of!((*target).objects), &prepared.prepared)?;
        drop(ipc);
        if let Some(bytes) = prepared.prepared.encoded_envelope() {
            let e = ReceivedInvocationEnvelope::decode(bytes)?;
            Self::validate_ordinary_provider_call(target, facts,
                ObjectRef::new(HandleType::Invocation, e.call_slot, e.call_generation).ok_or(KernelStatus::StalePermit)?)?;
        }
        Ok(())
    }

    pub(super) unsafe fn try_preflight_ordinary_provider_reply(target: *mut Self,
        execution: &FormalFirstVuExecution, request: CapInvokeRequest, now: Deadline,
        output: *mut PreparedFormalActiveProviderReply,
    ) -> Result<bool, KernelStatus> {
        let life = &*core::ptr::addr_of!((*target).lifecycle);
        let start = life.start_fact(execution.process())?;
        if !matches!(start.context.subject, ExecutionSubject::System { .. }) { return Ok(false); }
        if Self::validate_formal_current_content_execution(target, execution)? != start { return Err(KernelStatus::StalePermit); }
        let table = life.process_handle_table(start.process)?;
        let reply = table.resolve(request.target, HandleType::Reply, REPLY_USE)?;
        let (invocation, binding) = (&mut *core::ptr::addr_of_mut!((*target).replies))
            .binding_for_use(reply.object, start.process)?;
        let facts = Self::ordinary_provider_facts(target, start, binding.authority.endpoint)?;
        Self::validate_ordinary_provider_call(target, facts, invocation)?;
        let authority = InvocationAuthority::new(&mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).waits));
        let context = authority.call_context(invocation)?;
        let immutable = authority.request(invocation)?;
        let caller = context.origin.local_process().ok_or(KernelStatus::OperationDenied)?;
        let reply_request = c4_services::reply_request(request, start.process, now, false, false)?;
        let life = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let (provider_table, caller_table) = life.live_tables_mut(start.process, caller)?;
        let mut ipc = IpcAuthority::new(&mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).replies), &mut *core::ptr::addr_of_mut!((*target).waits));
        let carrier = core::ptr::addr_of_mut!((*output).prepared);
        crate::lifecycle::PreparedReplyWithBulkTerminal::initialize_empty_bulk(carrier);
        ipc.prepare_reply_attempt_into(provider_table, caller_table,
            &mut *core::ptr::addr_of_mut!((*target).objects), request.target, reply_request,
            crate::lifecycle::PreparedReplyWithBulkTerminal::reply_slot(carrier))?;
        core::ptr::addr_of_mut!((*output).current_process).write(execution.process());
        core::ptr::addr_of_mut!((*output).current_execution_thread).write(execution.thread());
        core::ptr::addr_of_mut!((*output).current_address_space_satp).write(execution.address_space_satp());
        core::ptr::addr_of_mut!((*output).current_frame).write(execution.frame());
        core::ptr::addr_of_mut!((*output).current_kernel_stack_top).write(execution.kernel_stack_top());
        core::ptr::addr_of_mut!((*output).generation).write((&*core::ptr::addr_of!((*target).boot_generation)).active_runtime_generation()?);
        core::ptr::addr_of_mut!((*output).provider_root_index).write(None);
        core::ptr::addr_of_mut!((*output).current_table_snapshot).write(provider_table.snapshot_id());
        core::ptr::addr_of_mut!((*output).caller_table_snapshot).write(caller_table.snapshot_id());
        core::ptr::addr_of_mut!((*output).caller_process).write(caller);
        core::ptr::addr_of_mut!((*output).reply_handle).write(request.target);
        core::ptr::addr_of_mut!((*output).operation).write(immutable.operation);
        core::ptr::addr_of_mut!((*output).delegated_result).write(None);
        core::ptr::addr_of_mut!((*output).ordinary_result).write(None);
        Ok(true)
    }
    pub(super) unsafe fn prepare_ordinary_provider_bulk(target: *mut Self,
        prepared: &mut PreparedFormalOrdinaryInvokeStart,
    ) -> Result<(), KernelStatus> {
        let facts = Self::ordinary_provider_facts(target, prepared.provider_start,
            prepared.prepared.caller_ref().endpoint())?;
        Self::validate_ordinary_provider_call(target, facts, prepared.prepared.caller_ref().invocation())?;
        if prepared.prepared.caller_ref().bulk_terminal_disposition() == BulkTerminalDisposition::NoBulk {
            return Ok(());
        }
        let life = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
        let views = &*core::ptr::addr_of!((*target).fault);
        let resident = (&mut *core::ptr::addr_of_mut!((*target).resident)).authority_mut()?;
        if !life.prepare_bulk_invocation_publication_into(prepared.prepared.caller_ref(), objects,
            views, resident, prepared.bulk.as_mut_ptr())? { return Err(KernelStatus::StalePermit); }
        prepared.has_bulk = true;
        Ok(())
    }

    pub(super) unsafe fn revalidate_formal_content_endpoint_start(target: *mut Self,
        prepared: &PreparedFormalOrdinaryInvokeStart,
    ) -> Result<bool, KernelStatus> {
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let life = &*core::ptr::addr_of!((*target).lifecycle);
        let (_, receipt) = ledger.active_started_root_runtime_facts(prepared.provider_start)?;
        let root = receipt.root_index();
        if !formal_content_endpoint_provider(ledger, root) { return Ok(false); }
        if life.start_fact(prepared.caller_start.process)? != prepared.caller_start
            || life.sealed_caller(prepared.caller_start.process)? != prepared.identities.caller
            || life.start_fact(prepared.provider_start.process)? != prepared.provider_start
            || life.sealed_caller(prepared.provider_start.process)? != prepared.identities.provider {
            return Err(KernelStatus::StalePermit);
        }
        let (handle, _, _, _) = formal_provider_endpoint_contract(ledger, root)
            .ok_or(KernelStatus::OperationDenied)?;
        let endpoint = life.process_handle_table(prepared.provider_start.process)?
            .resolve(handle, HandleType::Endpoint, canonical_mm_provider_wait_rights())?.object;
        if endpoint != prepared.prepared.caller_ref().endpoint() { return Err(KernelStatus::StalePermit); }
        let route = EndpointAuthority::new(&mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).waits)).route(endpoint)?;
        let authority = InvocationAuthority::new(&mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).waits));
        let invocation = prepared.prepared.caller_ref().invocation();
        validate_formal_content_invocation_provenance(ledger, root, prepared.identities.caller,
            route, prepared.identities.provider, endpoint, authority.reply_binding(invocation)?,
            authority.call_context(invocation)?, authority.audit_binding(invocation)?,
            authority.request(invocation)?, authority.expects_reply(invocation)?,
            authority.bulk_terminal_disposition(invocation)?)?;
        Ok(true)
    }

    pub(super) unsafe fn revalidate_ordinary_provider_reply(target: *mut Self,
        execution: &FormalFirstVuExecution, prepared: &PreparedFormalActiveProviderReply,
    ) -> Result<(), KernelStatus> {
        let life = &*core::ptr::addr_of!((*target).lifecycle);
        let start = Self::validate_formal_current_content_execution(target, execution)?;
        if execution.process() != prepared.current_process || execution.thread() != prepared.current_execution_thread
            || execution.address_space_satp() != prepared.current_address_space_satp
            || execution.frame() != prepared.current_frame || execution.kernel_stack_top() != prepared.current_kernel_stack_top
            || (&*core::ptr::addr_of!((*target).boot_generation)).active_runtime_generation()? != prepared.generation {
            return Err(KernelStatus::StalePermit);
        }
        let table = life.process_handle_table(start.process)?;
        let reply = table.resolve(prepared.reply_handle, HandleType::Reply, REPLY_USE)?;
        let (invocation, binding) = (&mut *core::ptr::addr_of_mut!((*target).replies))
            .binding_for_use(reply.object, start.process)?;
        let facts = Self::ordinary_provider_facts(target, start, binding.authority.endpoint)?;
        Self::validate_ordinary_provider_call(target, facts, invocation)?;
        let life = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let (provider, caller) = life.live_tables_mut(start.process, prepared.caller_process)?;
        if provider.snapshot_id() != prepared.current_table_snapshot
            || caller.snapshot_id() != prepared.caller_table_snapshot { return Err(KernelStatus::StalePermit); }
        let provider = provider as *const HandleTable<MAX_HANDLES_PER_PROCESS>;
        let caller = caller as *const HandleTable<MAX_HANDLES_PER_PROCESS>;
        let mut ipc = IpcAuthority::new(&mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).replies), &mut *core::ptr::addr_of_mut!((*target).waits));
        life.revalidate_reply_with_bulk_terminal(&mut ipc, &*provider, &*caller,
            &*core::ptr::addr_of!((*target).objects), &prepared.prepared)
    }

    pub(super) unsafe fn write_ordinary_provider_observation(target: *mut Self,
        execution: &FormalFirstVuExecution, waited_handle: RawHandle, rights: Rights,
        caller_start: StartFact, caller_lineage: FormalOrdinaryInvocationCallerLineage,
        facts: OrdinaryProviderFacts, output: *mut PreparedFormalOrdinaryInvocationObservation,
    ) -> Result<(), KernelStatus> {
        let life = &*core::ptr::addr_of!((*target).lifecycle);
        let table = life.process_handle_table(caller_start.process)?;
        let capability = *table.resolve(waited_handle, HandleType::Invocation, rights)?;
        Self::validate_ordinary_provider_call(target, facts, capability.object)?;
        let authority = InvocationAuthority::new(&mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).waits));
        macro_rules! put { ($field:ident, $value:expr) => { core::ptr::addr_of_mut!((*output).$field).write($value) }; }
        put!(current_process, execution.process()); put!(current_execution_thread, execution.thread());
        put!(current_address_space_satp, execution.address_space_satp()); put!(current_frame, execution.frame());
        put!(current_kernel_stack_top, execution.kernel_stack_top());
        put!(generation, (&*core::ptr::addr_of!((*target).boot_generation)).active_runtime_generation()?);
        put!(caller_start, caller_start); put!(caller_lineage, caller_lineage);
        put!(current_table_snapshot, table.snapshot_id()); put!(waited_handle, waited_handle);
        put!(waited_capability, capability); put!(waited_invocation, capability.object);
        put!(reply, authority.reply_binding(capability.object)?);
        put!(context, authority.call_context(capability.object)?);
        put!(audit, authority.audit_binding(capability.object)?);
        put!(immutable_request, authority.request(capability.object)?);
        put!(expects_reply, authority.expects_reply(capability.object)?);
        put!(bulk_terminal_disposition, authority.bulk_terminal_disposition(capability.object)?);
        put!(provider_root_index, None); put!(provider_start, facts.start); put!(provider_identity, facts.identity);
        put!(provider_table_snapshot, life.process_handle_table(facts.start.process)?.snapshot_id());
        put!(canonical_provider_endpoint, facts.endpoint); put!(route, facts.route);
        Ok(())
    }

    #[cfg(target_arch = "riscv64")]
    pub(super) unsafe fn try_preflight_ordinary_provider_endpoint_wait(target: *mut Self,
        execution: &FormalFirstVuExecution, request: WaitControlRequest,
        scheduler_target: Option<(ObjectRef, ObjectRef, usize)>, output: *mut PreparedFormalEndpointWait,
    ) -> Result<bool, KernelStatus> {
        let life = &*core::ptr::addr_of!((*target).lifecycle);
        let start = life.start_fact(execution.process())?;
        if !matches!(start.context.subject, ExecutionSubject::System { .. }) { return Ok(false); }
        let (raw, interests) = match request.arguments {
            WaitArguments::One { target, interests, .. }
                if request.control.operation() == WaitOperation::WaitOne && request.control.spec_count() == 0 =>
                (target, interests),
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        if interests != ENDPOINT_REQUEST_AVAILABLE { return Err(KernelStatus::OperationDenied); }
        let facts = Self::current_ordinary_provider(target, execution, raw)?.ok_or(KernelStatus::OperationDenied)?;
        let now = Self::formal_boot_now(target)?;
        let deadline = validate_formal_object_wait_deadline(now, request)?;
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let trap = FormalWaitTrapIdentity::capture(life, ledger, execution)?;
        let table = life.process_handle_table(start.process)?;
        let rights = Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits());
        let capability = *table.resolve(raw, HandleType::Endpoint, rights)?;
        let arena = &*core::ptr::addr_of!((*target).endpoints);
        let source = arena.resolve_wait_source(facts.endpoint, capability.grant.bounds.rights, interests)?;
        let revocation = arena.current_revocation(facts.endpoint)?;
        (&*core::ptr::addr_of!((*target).waits)).source_snapshot(source)?;
        let (target_start, address_space) = match scheduler_target {
            Some((process, thread, satp)) => {
                let (start, switch) = Self::preflight_formal_active_wait_target(target, execution, process, thread, satp)?;
                (Some(start), Some(switch))
            }
            None => {
                let old = ObjectRef::new(HandleType::AddressSpace, start.address_space.slot,
                    start.address_space.generation).ok_or(KernelStatus::StalePermit)?;
                let hart = life.current_formal_virtual_hart(execution)?;
                (None, Some(life.preflight_address_space_switch(Some(old), None, hart)?))
            }
        };
        output.write(PreparedFormalEndpointWait { address_space,
            current_thread: ThreadKey::new(execution.thread().slot, execution.thread().generation)
                .ok_or(KernelStatus::StalePermit)?, request, now, deadline, target_start, trap,
            waited_handle: raw, waited_capability: capability, wait_source: source, waited_revocation: revocation });
        Ok(true)
    }

}
