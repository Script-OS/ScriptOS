//! First activation uses the original local audit window and protected pair observation.
use super::*;
use shared::local_workspace_channel::binding::{ChannelBinding, StartupCheckpoint};

pub(crate) fn interactive_gate(
    pair: ChannelBinding,
    local: StartupCheckpoint,
    system: bool,
) -> Result<[u64; 3], KernelStatus> {
    pair.validate().map_err(|_| KernelStatus::StalePermit)?;
    let peer = pair.peer_startup_checkpoint.ok_or(KernelStatus::WouldBlock)?;
    if !local.durable() || !peer.durable() { return Err(KernelStatus::WouldBlock); }
    // The SYSTEM Raw provider must still be advertised by its actual protected kernel.
    if !system && pair.peer_exports[1].is_none() { return Err(KernelStatus::WouldBlock); }
    let (system_cut, normal_cut) = if system { (local.cut, peer.cut) } else { (peer.cut, local.cut) };
    Ok([system_cut, normal_cut, pair.channel_generation])
}

impl<PUB> ProductionRuntimeAuthority<PUB>
where PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS> {
    #[cfg(all(target_arch = "riscv64", feature = "formal-m1"))]
    pub(crate) unsafe fn dispatch_formal_boot_checkpoint(
        target: *mut Self, execution: &FormalFirstVuExecution, request: CapInvokeRequest,
    ) -> Result<TrapResultWords, KernelStatus> {
        use shared::kernel_abi::*;
        let (start, _, expected) = Self::rebind_formal_current_ordinary_root(target, execution)?;
        if request.control.operation() != PROCESS_OPERATION_BOOT_CHECKPOINT
            || request.control.mode() != InvokeMode::Blocking
            || request.control.inline_count() != 1 || request.control.attachment_count() != 0
            || request.inline_words[0] > 1 || request.inline_words[1] != 0
            || request.descriptor != RawHandle::INVALID || request.target != expected
        { return Err(KernelStatus::InvalidDescriptor); }
        let now = Self::formal_boot_now(target)?;
        let end = Deadline::new(request.deadline.ticks, request.deadline.clock_epoch);
        if end.clock_epoch != now.clock_epoch { return Err(KernelStatus::ClockEpochMismatch); }
        if end.ticks <= now.ticks { return Err(KernelStatus::DeadlineExceeded); }
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let generation = ledger.preflight_user_execution_admission()?;
        let (root, _) = ledger.active_ready_root_runtime_facts(start)?;
        if root.entry_contract != shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID
            || root.root_index != if ledger.runtime_local_source_identity()?.ok_or(KernelStatus::OperationDenied)?.is_system() {
                shared::boot_policy::M1_SYSTEM_ROOT_COUNT - 1
            } else { shared::boot_policy::M1_NORMAL_ROOT_COUNT - 1 }
        { return Err(KernelStatus::OperationDenied); }
        let life = &*core::ptr::addr_of!((*target).lifecycle);
        let right = Rights::from_bits(PROCESS_RIGHT_DESCRIBE_BOOT_CONTEXT);
        let cap = *life.process_handle_table(start.process)?.resolve(expected, HandleType::Process, right)?;
        if cap.object != start.process || cap.is_borrowed() { return Err(KernelStatus::OperationDenied); }
        cap.grant.permits(right, end, 1, life.live_process_revocation(start.process)?)
            .map_err(map_grant_use_error)?;
        let mut invocations = InvocationAuthority::new(
            &mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).waits));
        let words = invocations.update_boot_checkpoint(generation, request.inline_words[0] == 1)?;
        Ok(TrapResultWords { words: [0, words[0], words[1], words[2]] })
    }

    #[cfg(all(target_arch = "riscv64", feature = "formal-m1"))]
    pub(crate) unsafe fn dispatch_formal_observe_interactive_gate(
        target: *mut Self, execution: &FormalFirstVuExecution, request: CapInvokeRequest,
    ) -> Result<TrapResultWords, KernelStatus> {
        use shared::kernel_abi::*;
        let start = Self::validate_formal_current_content_execution(target, execution)?;
        if request.control.operation() != PROCESS_OPERATION_OBSERVE_INTERACTIVE_GATE {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let life = &*core::ptr::addr_of!((*target).lifecycle);
        let table = life.process_handle_table(start.process)?;
        let now = Self::formal_boot_now(target)?;
        // Same original live ProcessSelf/right/layout/source admission as the normal observation.
        let mut observation = request;
        observation.control = CapInvokeControl::new(PROCESS_OPERATION_OBSERVE_NORMAL_WORKSPACE,
            request.control.mode(), request.control.inline_count(), request.control.attachment_count())
            .ok_or(KernelStatus::InvalidDescriptor)?;
        Self::observe_current_normal_workspace(target, start.process, table, observation, now)?;
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let generation = ledger.preflight_user_execution_admission()?;
        let system = ledger.runtime_local_source_identity()?.ok_or(KernelStatus::OperationDenied)?.is_system();
        let pair = Self::refresh_formal_local_workspace_binding(target, generation)?.ok_or(KernelStatus::WouldBlock)?;
        let local = Self::current_startup_checkpoint(target, generation)?.ok_or(KernelStatus::WouldBlock)?;
        let words = interactive_gate(pair, local, system)?;
        Ok(TrapResultWords { words: [0, words[0], words[1], words[2]] })
    }

    #[cfg(all(target_arch = "riscv64", feature = "formal-m1"))]
    pub(crate) unsafe fn current_startup_checkpoint(target: *mut Self, generation: BootGenerationId)
        -> Result<Option<StartupCheckpoint>, KernelStatus> {
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        if ledger.runtime_local_source_identity()?.is_some_and(|source| source.is_system()) {
            let boot = &*core::ptr::addr_of!((*target).boot);
            let instance = boot.local_workspace_instance(generation)?.ok_or(KernelStatus::WouldBlock)?;
            let life = &*core::ptr::addr_of!((*target).lifecycle);
            let endpoints = EndpointAuthority::new(&mut *core::ptr::addr_of_mut!((*target).endpoints),
                &mut *core::ptr::addr_of_mut!((*target).waits));
            if current_local_workspace_provider(ledger, life, &endpoints, instance, 1).is_err() {
                return Ok(None);
            }
        }
        let invocations = InvocationAuthority::new(
            &mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).waits));
        let [cut, acknowledged_cut, ready] = invocations.read_boot_checkpoint(generation)?;
        Ok((cut != 0 && ready == 1).then_some(StartupCheckpoint { cut, acknowledged_cut }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_gate_requires_both_current_ack_cursors_in_one_exact_pair() {
        use shared::local_workspace_channel::{KernelInstance, binding::NO_ADVERTISEMENTS};
        let instance = |workspace_id, kernel_generation| KernelInstance { workspace_id,
            workspace_generation: 2, kernel_generation, kernel_revision: [9;32] };
        let local = StartupCheckpoint { cut: 10, acknowledged_cut: 10 };
        let mut pair = ChannelBinding { machine_epoch: 4, channel_generation: 5,
            local: instance(1, 6), peer: instance(2, 7), peer_exports: NO_ADVERTISEMENTS,
            peer_startup_checkpoint: None };
        assert_eq!(interactive_gate(pair, local, true), Err(KernelStatus::WouldBlock));
        pair.peer_startup_checkpoint = Some(StartupCheckpoint { cut: 20, acknowledged_cut: 19 });
        assert_eq!(interactive_gate(pair, local, true), Err(KernelStatus::WouldBlock));
        pair.peer_startup_checkpoint.as_mut().unwrap().acknowledged_cut = 20;
        assert_eq!(interactive_gate(pair, local, true), Ok([10, 20, 5]));
        assert_eq!(interactive_gate(pair, StartupCheckpoint { acknowledged_cut: 9, ..local }, true),
            Err(KernelStatus::WouldBlock));
        // Lost/withdrawn remote readiness cannot reuse a previously observed durable result.
        pair.peer_startup_checkpoint = None;
        assert_eq!(interactive_gate(pair, local, true), Err(KernelStatus::WouldBlock));
    }
}
