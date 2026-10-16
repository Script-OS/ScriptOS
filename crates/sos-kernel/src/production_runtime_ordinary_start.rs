//! Ordinary PM request provenance. The original Invocation owns the request
//! reservation; these checks add neither a permit registry nor a cleanup journal.
use super::*;
use crate::lifecycle::PreparedOrdinaryStartPermitMove;

fn pm_role() -> u64 {
    shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS[shared::system_boot::C3_PM_ROOT_INDEX as usize]
}

fn assembler_role() -> u64 {
    shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS[shared::system_boot::ASSEMBLER_ROOT_INDEX]
}

pub(super) fn ordinary_cancel_status(
    cause: crate::invocation::InvocationTerminalCause,
) -> Result<KernelStatus, KernelStatus> {
    match cause {
        crate::invocation::InvocationTerminalCause::Cancel => Ok(KernelStatus::Cancelled),
        crate::invocation::InvocationTerminalCause::Deadline => Ok(KernelStatus::DeadlineExceeded),
        _ => Err(KernelStatus::StalePermit),
    }
}

pub(super) fn is_ordinary_pm_provider(
    ledger: &BootGenerationLedger,
    root: u32,
) -> Result<bool, KernelStatus> {
    Ok(ledger.runtime_local_source_identity()?.is_some()
        && ledger.runtime_root_role(root)?.raw() == pm_role())
}

impl<PUB> ProductionRuntimeAuthority<PUB>
where
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    /// Mint before borrowing the two publication tables. The later IPC allocator
    /// binds its actual Invocation to this exact source/destination proof.
    #[cfg(target_arch = "riscv64")]
    pub(super) unsafe fn preflight_ordinary_pm_start_move(
        target: *mut Self,
        caller: StartFact,
        provider: StartFact,
        endpoint: ObjectRef,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> Result<PreparedOrdinaryStartPermitMove, KernelStatus> {
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let (caller_root, _) = ledger.active_started_root_runtime_facts(caller)?;
        let (provider_root, _) = ledger.active_started_root_runtime_facts(provider)?;
        if !is_ordinary_pm_provider(ledger, provider_root.root_index)?
            || caller_root.role.raw() != assembler_role()
            || caller_root.entry_contract != shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID
            || formal_ordinary_invoke_client_handle(
                ledger,
                caller_root.root_index,
                provider_root.root_index,
            ) != Some(request.target)
        {
            return Err(KernelStatus::OperationDenied);
        }
        let (provider_handle, _, _, _) =
            formal_provider_endpoint_contract(ledger, provider_root.root_index)
                .ok_or(KernelStatus::OperationDenied)?;
        let slot = provider_handle
            .decode()
            .ok_or(KernelStatus::StalePermit)?
            .slot;
        let boot = &*core::ptr::addr_of!((*target).boot);
        if boot.initial_handle_object(provider_root.root_index as usize, slot as usize)
            != Some(endpoint)
        {
            return Err(KernelStatus::StalePermit);
        }
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let table = lifecycle.process_handle_table(caller.process)?;
        let parsed = read_invocation_descriptor(
            table,
            &*core::ptr::addr_of!((*target).objects),
            request.descriptor,
            1,
            now,
        )?;
        if request.control.mode() != InvokeMode::Start
            || request.control.operation() != shared::process_service::START_ORDINARY
            || request.control.inline_count() != 0
            || request.inline_words != [0, 0]
            || request.control.attachment_count() != 1
            || !parsed.words().is_empty()
            || parsed.attachments().len() != 1
            || parsed.own_guard().is_some()
            || parsed.delegation_parent().is_some()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let attachment = parsed.attachments()[0];
        if attachment.mode != TransferMode::Move
            || attachment.requested
                != security::GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let permit = table
            .resolve(attachment.source, HandleType::StartPermit, Rights::NONE)?
            .object;
        lifecycle.preflight_ordinary_start_permit_ipc_move(
            table,
            attachment.source,
            caller,
            endpoint,
            permit,
        )
    }

    /// Cleanup uses immutable original IPC/boot provenance even after PM or the
    /// assembler died. It does not reauthorize a service effect in Unhealthy.
    pub(super) unsafe fn validate_retained_ordinary_pm_request(
        target: *mut Self,
        provider: ObjectRef,
        invocation: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let generation = ledger.generation().ok_or(KernelStatus::WrongState)?;
        let pm = ledger
            .root_materialization_receipt(shared::system_boot::C3_PM_ROOT_INDEX as usize)
            .map_err(published_root_closure_status)?;
        if pm.process() != provider
            || pm.generation() != generation
            || pm.role().raw() != pm_role()
            || !is_ordinary_pm_provider(ledger, pm.root_index())?
        {
            return Err(KernelStatus::OperationDenied);
        }
        let (_, interface, revision, operations) =
            formal_provider_endpoint_contract(ledger, pm.root_index())
                .ok_or(KernelStatus::OperationDenied)?;
        let invocations = &mut *core::ptr::addr_of_mut!((*target).invocations);
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        let authority = InvocationAuthority::new(invocations, waits);
        let request = authority.request(invocation)?;
        let binding = authority.reply_binding(invocation)?;
        let context = authority.call_context(invocation)?;
        let audit = authority.audit_binding(invocation)?;
        let expected = pm.expected_context();
        if request.expected_interface_revision != revision
            || request.operation != shared::process_service::START_ORDINARY
            || request.inline_count != 0
            || request.inline != [0; 2]
            || request.descriptor_word_count != 0
            || request.descriptor_words.iter().any(|word| *word != 0)
            || request.attachment_count != 1
            || !authority.expects_reply(invocation)?
            || authority.bulk_terminal_disposition(invocation)? != BulkTerminalDisposition::NoBulk
            || binding.authority.provider != provider
            || binding.call != context.call
            || binding.deadline != context.deadline
            || binding.caller != context.origin.process
            || context.origin != context.current_sender
            || context.origin != context.charge_owner
            || context.delegation.depth != 0
            || context.delegation.parent_call.is_some()
            || audit.interface_id != interface
            || audit.interface_revision != revision
            || audit.operation_set_id != operations
            || audit.mode != InvokeMode::Start
            || audit.provider_identity.process != provider
            || audit.provider_identity.subject != expected.subject
            || audit.provider_identity.workspace != expected.workspace
            || audit.provider_identity.package_instance != expected.package_instance
            || audit.provider_package_instance_id != [expected.package_instance.raw(), 0]
            || audit.provider_workspace_id != [expected.workspace.workspace.raw(), 0]
            || audit.provider_identity.issuer
                != (crate::lifecycle::PermitIssuer::BootServiceSet { generation })
        {
            return Err(KernelStatus::StalePermit);
        }
        let caller = context.origin;
        let known = ledger
            .known_root_mask()
            .map_err(published_root_closure_status)?;
        let mut original_assembler = false;
        for index in 0..shared::boot_bundle::MAX_BOOT_ROOTS {
            if known & (1 << index) == 0 {
                continue;
            }
            let receipt = ledger
                .root_materialization_receipt(index)
                .map_err(published_root_closure_status)?;
            if receipt.process() != caller.process {
                continue;
            }
            let original = receipt.expected_context();
            original_assembler = receipt.generation() == generation
                && receipt.role().raw() == assembler_role()
                && original.subject == caller.subject
                && original.workspace == caller.workspace
                && original.package_instance == caller.package_instance
                && caller.issuer == (crate::lifecycle::PermitIssuer::BootServiceSet { generation });
        }
        if !original_assembler {
            return Err(KernelStatus::StalePermit);
        }
        let (handle, _, _, _) = formal_provider_endpoint_contract(ledger, pm.root_index())
            .ok_or(KernelStatus::OperationDenied)?;
        let slot = handle.decode().ok_or(KernelStatus::StalePermit)?.slot;
        let boot = &*core::ptr::addr_of!((*target).boot);
        if boot.initial_handle_object(pm.root_index() as usize, slot as usize)
            != Some(binding.authority.endpoint)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// Check every selected terminal before the first effect. The fresh release
    /// snapshot here is read-only; the actual IPC plan retains its original one.
    pub(super) unsafe fn preflight_ordinary_pm_request_terminal(
        target: *mut Self,
        provider: ObjectRef,
        release: &crate::capability::PreparedRequestAttachmentRelease,
        status: KernelStatus,
    ) -> Result<bool, KernelStatus> {
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let table = lifecycle.process_handle_table(provider)?;
        let Some(custody) =
            crate::capability::prepare_release_ordinary_start_permit_request_attachments(
                table, release,
            )?
        else {
            return Ok(false);
        };
        Self::validate_retained_ordinary_pm_request(target, provider, custody.invocation())?;
        let fresh =
            crate::capability::preflight_release_request_attachments(table, release.invocation())?;
        if fresh != *release {
            return Err(KernelStatus::StalePermit);
        }
        let _prepared = lifecycle
            .preflight_ordinary_start_permit_reserved_failure_for_process(
                provider, custody, fresh, status,
            )?
            .ok_or(KernelStatus::StalePermit)?;
        Ok(true)
    }

    /// The caller holds the original joint gate and has preflighted the whole
    /// terminal set. Earlier entries may only have removed distinct reservations,
    /// so capture this entry's current full table snapshot without weakening it.
    pub(super) unsafe fn commit_ordinary_pm_request_terminal(
        target: *mut Self,
        provider: ObjectRef,
        release: crate::capability::PreparedRequestAttachmentRelease,
        status: KernelStatus,
    ) -> crate::lifecycle::OrdinaryStartPermitRequestTerminal {
        Self::validate_retained_ordinary_pm_request(target, provider, release.invocation())
            .expect("the original joint gate retains PM request provenance");
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let custody = crate::capability::prepare_release_ordinary_start_permit_request_attachments(
            lifecycle
                .process_handle_table(provider)
                .expect("original provider generation"),
            &release,
        )
        .expect("earlier prefix commits only remove distinct reservations")
        .expect("selected typed terminal retains its unique StartPermit reservation");
        let prepared = lifecycle
            .preflight_ordinary_start_permit_reserved_failure_for_process(
                provider, custody, release, status,
            )
            .expect("all lifecycle terminals passed before the first effect")
            .expect("selected ordinary request has a lifecycle terminal plan");
        lifecycle.commit_ordinary_start_permit_reserved_failure_owned(prepared)
    }

    /// Validate the complete original FIFO prefix before removing any custody.
    /// Received handles are not reservations and cannot be inferred closed here.
    pub(super) unsafe fn preflight_ordinary_pm_receive_terminals(
        target: *mut Self,
        provider: ObjectRef,
        prepared: &PreparedBoundedReceive<4, 6, PRODUCTION_THREAD_SLOTS>,
    ) -> Result<(), KernelStatus> {
        for (index, release) in prepared.request_releases() {
            if !Self::preflight_ordinary_pm_request_terminal(
                target,
                provider,
                release,
                prepared.request_terminal_status(index),
            )? {
                return Err(KernelStatus::StalePermit);
            }
        }
        Ok(())
    }

    /// Consume each original release exactly once. The caller has already joined
    /// the FIFO, readiness, delivery and lifecycle snapshots in the same gate.
    pub(super) unsafe fn commit_ordinary_pm_receive_terminals(
        target: *mut Self,
        provider: ObjectRef,
        prepared: &mut PreparedBoundedReceive<4, 6, PRODUCTION_THREAD_SLOTS>,
        receipts: &mut [Option<crate::lifecycle::OrdinaryStartPermitRequestTerminal>; 4],
    ) {
        Self::preflight_ordinary_pm_receive_terminals(target, provider, prepared)
            .expect("all original FIFO lifecycle terminals pass before the first effect");
        let mut selected = [false; 4];
        for (index, _) in prepared.request_releases() {
            selected[index] = true;
        }
        for (index, selected) in selected.into_iter().enumerate() {
            if selected {
                let status = prepared.request_terminal_status(index);
                let release = prepared
                    .take_request_release(index)
                    .expect("the original selected request release remains owned");
                receipts[index] = Some(Self::commit_ordinary_pm_request_terminal(
                    target, provider, release, status,
                ));
            }
        }
    }

    /// Intercept only an undelivered ordinary request in the original D90 loop.
    /// Other pending calls and already-Received owned handles use their own tails.
    pub(super) unsafe fn progress_ordinary_pm_reserved_provider_death(
        target: *mut Self,
        termination: TerminationFact,
        now: Deadline,
        admit_wakes: &mut impl FnMut(
            &crate::wait::PreparedReadinessBatch<PRODUCTION_THREAD_SLOTS, 2>,
        ) -> Result<(), KernelStatus>,
    ) -> Result<Option<WakeBatch<PRODUCTION_THREAD_SLOTS>>, KernelStatus> {
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let pm = ledger
            .root_materialization_receipt(shared::system_boot::C3_PM_ROOT_INDEX as usize)
            .map_err(published_root_closure_status)?;
        if pm.process() != termination.process || !is_ordinary_pm_provider(ledger, pm.root_index())?
        {
            return Ok(None);
        }
        let provider = termination.process;
        let mut prepared = {
            let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
            let mut ipc = IpcAuthority::new(
                &mut *core::ptr::addr_of_mut!((*target).endpoints),
                &mut *core::ptr::addr_of_mut!((*target).invocations),
                &mut *core::ptr::addr_of_mut!((*target).replies),
                &mut *core::ptr::addr_of_mut!((*target).waits),
            );
            if ipc
                .preflight_begin_provider_death(provider)?
                .newly_closing_count()
                != 0
            {
                return Err(KernelStatus::WrongState);
            }
            let Some(invocation) = ipc.next_pending_provider_invocation(provider)? else {
                return Ok(None);
            };
            ipc.prepare_provider_dead_attempt(
                lifecycle.process_handle_table(provider)?,
                provider,
                invocation,
                now,
            )?
        };
        let Some(release) = prepared.request_release() else {
            return Ok(None);
        };
        if !Self::preflight_ordinary_pm_request_terminal(
            target,
            provider,
            release,
            KernelStatus::ProviderDead,
        )? {
            return Ok(None);
        }
        admit_wakes(prepared.wait_preview())?;
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        lifecycle.begin_reclaim(provider, termination.exit)?;
        let receipt = Self::commit_ordinary_pm_request_terminal(
            target,
            provider,
            prepared
                .take_request_release()
                .expect("selected original ProviderDead request release"),
            KernelStatus::ProviderDead,
        );
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let mut ipc = IpcAuthority::new(
            &mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).replies),
            &mut *core::ptr::addr_of_mut!((*target).waits),
        );
        ipc.commit_ordinary_start_permit_provider_dead_preterminal(
            lifecycle
                .process_handle_table(provider)
                .expect("D90 retains the original publication table"),
            &mut prepared,
            &receipt,
        );
        Ok(Some(ipc.commit_provider_dead_terminal(prepared)))
    }
}
