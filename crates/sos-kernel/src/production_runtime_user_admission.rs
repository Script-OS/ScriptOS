//! One protected handoff from the original Identity provider to the original NORMAL Assembler.
//! Neither Native payload words nor equal-shaped public claims confer authority.
use super::*;
use shared::local_workspace_channel::{
    user_admission::{UserAdmission, INTERFACE_ID},
    RequestBinding,
};

/// The original Endpoint owner reads the retained reference and revokes it only after a
/// confirmed private staging. A busy channel leaves the same object live for retry.
pub(crate) fn commit_user_admission_handoff<
    const E: usize,
    const Q: usize,
    const T: usize,
    const S: usize,
    const R: usize,
>(
    endpoints: &mut EndpointAuthority<'_, E, Q, T, S, R>,
    reference: ObjectRef,
    issuer: ObjectRef,
    stage: impl FnOnce(u64, [u64; 10]) -> Result<(), KernelStatus>,
) -> Result<u64, KernelStatus> {
    let (actual, key, facts) = endpoints.resolve_service_reference(reference, INTERFACE_ID)?;
    if actual != issuer {
        return Err(KernelStatus::OperationDenied);
    }
    shared::identity_admission::Claims::from_words(facts).ok_or(KernelStatus::InvalidDescriptor)?;
    stage(key, facts)?;
    endpoints
        .revoke_service_reference(reference, issuer)
        .expect("same mutation gate retained the exact source issuer and reference");
    Ok(key)
}

fn shape(request: CapInvokeRequest, now: Deadline) -> Result<(), KernelStatus> {
    let output = request.control.operation() == shared::kernel_abi::PROCESS_OPERATION_IMPORT_USER_ADMISSION
        && request.target.decode().is_some_and(|parts| parts.kind == HandleType::Process)
        && request.control.inline_count() == 1;
    if request.control.mode() != InvokeMode::Blocking
        || request.control.inline_count() != u8::from(output)
        || request.control.attachment_count() != 0
        || request.inline_words[1] != 0
        || (if output { request.inline_words[0] == 0 } else { request.inline_words[0] != 0 })
        || request.descriptor != RawHandle::INVALID
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if request.deadline.clock_epoch != now.clock_epoch {
        return Err(KernelStatus::ClockEpochMismatch);
    }
    if request.deadline.ticks <= now.ticks {
        return Err(KernelStatus::DeadlineExceeded);
    }
    Ok(())
}
impl<PUB> ProductionRuntimeAuthority<PUB>
where
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_user_admission_handoff(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
    ) -> Result<TrapResultWords, KernelStatus> {
        let start = Self::validate_formal_current_content_execution(target, execution)?;
        let now = Self::formal_boot_now(target)?;
        shape(request, now)?;
        Self::preflight_ordinary_live_runtime_owner(target, &start, None)?;
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let generation = ledger.active_runtime_generation()?;
        if !ledger
            .runtime_local_source_identity()?
            .is_some_and(|source| source.is_system())
        {
            return Err(KernelStatus::OperationDenied);
        }
        let life = &*core::ptr::addr_of!((*target).lifecycle);
        let (birth, parent) = life
            .ordinary_live_namespace_birth(start.process, start.lifecycle_epoch)?
            .ok_or(KernelStatus::OperationDenied)?;
        let parent = parent.ok_or(KernelStatus::OperationDenied)?;
        if birth.checked_target.is_none()
            || birth.checked_target != ledger.runtime_ordinary_identity_target()?
        {
            return Err(KernelStatus::OperationDenied);
        }
        // Rejoin the original SYSTEM Assembler birth and live issuer, rather than trusting
        // a package name or an interface ID chosen by a generic provider.
        let source_start = life.start_fact(birth.source_owner)?;
        let (root, _) = ledger.active_ready_root_runtime_facts(source_start)?;
        if root.entry_contract != shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID
            || root.root_index != shared::boot_policy::M1_SYSTEM_ROOT_COUNT - 1
            || source_start.context.workspace != start.context.workspace
            || life
                .system_launch_issuer_revocation(birth.source_owner, parent.issuer())?
                .epoch
                != u64::from(parent.revocation_epoch())
        {
            return Err(KernelStatus::StalePermit);
        }
        let table = life.process_handle_table(start.process)?;
        let reference = *table.resolve(
            request.target,
            HandleType::ServiceReference,
            Rights::from_bits(1),
        )?;
        {
            let endpoints = EndpointAuthority::new(
                &mut *core::ptr::addr_of_mut!((*target).endpoints),
                &mut *core::ptr::addr_of_mut!((*target).waits),
            );
            reference
                .grant
                .permits(
                    Rights::from_bits(1),
                    now,
                    1,
                    endpoints.current_revocation(reference.object)?,
                )
                .map_err(map_grant_use_error)?;
        }
        if reference.is_borrowed() {
            return Err(KernelStatus::OperationDenied);
        }
        let pair = Self::refresh_formal_local_workspace_binding(target, generation)?
            .ok_or(KernelStatus::WouldBlock)?;
        let boot = &mut *core::ptr::addr_of_mut!((*target).boot);
        let sequence = boot.next_local_workspace_source_sequence()?;
        let mut endpoints = EndpointAuthority::new(
            &mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).waits),
        );
        let key = commit_user_admission_handoff(
            &mut endpoints,
            reference.object,
            start.process,
            |key, facts| {
                let claims = shared::identity_admission::Claims::from_words(facts)
                    .ok_or(KernelStatus::InvalidDescriptor)?;
                let admission = UserAdmission {
                    binding: RequestBinding {
                        machine_epoch: pair.machine_epoch,
                        channel_generation: pair.channel_generation,
                        sequence,
                        export_id: 3,
                        export_generation: key,
                        source: pair.local,
                        destination: pair.peer,
                    },
                    facts,
                };
                admission
                    .validate()
                    .map_err(|_| KernelStatus::OperationDenied)?;
                if claims.clock_epoch != now.clock_epoch {
                    return Err(KernelStatus::ClockEpochMismatch);
                }
                if claims.expires_ticks <= now.ticks
                    || claims.expires_ticks > reference.grant.bounds.deadline.ticks
                {
                    return Err(KernelStatus::DeadlineExceeded);
                }
                let bytes = admission
                    .encode()
                    .map_err(|_| KernelStatus::InvalidDescriptor)?;
                // Staging reserves the original single mailbox but NORMAL cannot receive it yet.
                crate::boot_resident_gateway::submit_user_admission(&bytes)
            },
        )?;
        // Revocation above precedes the HS visibility commit. Even a physical timer switch
        // after staging sees no message until this second protected doorbell succeeds.
        crate::boot_resident_gateway::commit_user_admission()?;
        boot.commit_local_workspace_one_shot_sequence(sequence);
        Ok(TrapResultWords {
            words: [0, key, 0, 0],
        })
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_user_admission_import(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
    ) -> Result<TrapResultWords, KernelStatus> {
        let (start, index, expected) =
            Self::rebind_formal_current_ordinary_root(target, execution)?;
        let now = Self::formal_boot_now(target)?;
        shape(request, now)?;
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let generation = ledger.preflight_user_execution_admission()?;
        let local = ledger
            .runtime_local_source_identity()?
            .filter(|source| !source.is_system())
            .ok_or(KernelStatus::OperationDenied)?;
        let (root, _) = ledger.active_ready_root_runtime_facts(start)?;
        if request.target != expected
            || index != shared::boot_policy::M1_NORMAL_ROOT_COUNT - 1
            || root.entry_contract != shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID
        {
            return Err(KernelStatus::OperationDenied);
        }
        let life = &*core::ptr::addr_of!((*target).lifecycle);
        let capability = *life.process_handle_table(start.process)?.resolve(
            request.target,
            HandleType::Process,
            Rights::from_bits(shared::kernel_abi::PROCESS_RIGHT_IMPORT_USER_ADMISSION),
        )?;
        if capability.object != start.process {
            return Err(KernelStatus::OperationDenied);
        }
        capability
            .grant
            .permits(
                Rights::from_bits(shared::kernel_abi::PROCESS_RIGHT_IMPORT_USER_ADMISSION),
                Deadline::new(request.deadline.ticks, request.deadline.clock_epoch),
                1,
                life.live_process_revocation(start.process)?,
            )
            .map_err(map_grant_use_error)?;
        let pair = Self::refresh_formal_local_workspace_binding(target, generation)?
            .ok_or(KernelStatus::WouldBlock)?;
        if pair.local.workspace_id != local.workspace_id() {
            return Err(KernelStatus::StalePermit);
        }
        let admission = crate::boot_resident_gateway::receive_user_admission()?
            .ok_or(KernelStatus::WouldBlock)?
            .require_pair(pair, true)
            .map_err(|_| KernelStatus::StalePermit)?;
        let facts = admission.facts;
        let claims = shared::identity_admission::Claims::from_words(facts)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let end = AbsoluteDeadline::new(claims.expires_ticks, claims.clock_epoch);
        if request.control.inline_count() == 1 {
            // The source key is the actual pair-bound handoff identity. Copy before import,
            // so a bad ordinary output cannot consume the one-shot or leak a fresh LA.
            let life = &*core::ptr::addr_of!((*target).lifecycle);
            let output = life.prepare_current_user_range(request.inline_words[0], 8,
                crate::lifecycle::CurrentUserAccess::Write)?;
            crate::uaccess::copy_to_current_user(output,
                &admission.binding.export_generation.to_le_bytes())?;
        }
        let life = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let imported = life.import_user_launch_authority(
            start.process,
            crate::lifecycle::UserId::new(facts[0]).ok_or(KernelStatus::InvalidDescriptor)?,
            start.context.workspace,
            end,
            now,
        );
        // An expired one-shot is terminally discarded; temporary local capacity stays retained.
        let handle = match imported {
            Ok(handle) => handle,
            Err(error @ (KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch)) => {
                crate::boot_resident_gateway::acknowledge_user_admission()?;
                return Err(error);
            }
            Err(error) => return Err(error),
        };
        if let Err(error) = crate::boot_resident_gateway::acknowledge_user_admission() {
            life.close_local_system_launch_authority(start.process, handle)
                .expect("fresh imported User authority has no drafts or staged handles");
            return Err(error);
        }
        Ok(TrapResultWords {
            words: [0, handle.raw(), facts[0], facts[8]],
        })
    }
}
