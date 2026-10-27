//! Production adapters for anonymous streams owned by the original ObjectAuthority.
use super::*;
use shared::byte_stream::*;
use zeroize::Zeroizing;

impl<PUB> ProductionRuntimeAuthority<PUB>
where
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_create_byte_channel(
        target: *mut Self, execution: &FormalFirstVuExecution, request: CapInvokeRequest,
    ) -> Result<TrapResultWords, KernelStatus> {
        Self::dispatch_formal_create_byte_channel_with_clock(target, execution, request,
            || Self::formal_boot_now(target))
    }

    pub(crate) unsafe fn dispatch_formal_create_byte_channel_with_clock(
        target: *mut Self, execution: &FormalFirstVuExecution, request: CapInvokeRequest,
        clock: impl FnOnce() -> Result<Deadline, KernelStatus>,
    ) -> Result<TrapResultWords, KernelStatus> {
        Self::validate_formal_current_execution(target, execution)?;
        if request.control.operation() != shared::kernel_abi::PROCESS_OPERATION_CREATE_BYTE_CHANNEL
            || request.control.mode() != InvokeMode::Blocking
            || request.control.inline_count() != 0 || request.control.attachment_count() != 0
            || request.inline_words != [0; 2] || request.descriptor != RawHandle::INVALID
            || request.deadline != shared::kernel_abi::AbsoluteDeadline::new(0, 0)
        { return Err(KernelStatus::InvalidDescriptor); }
        let now = clock()?;
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let required = Rights::from_bits(shared::kernel_abi::PROCESS_RIGHT_CREATE_BYTE_CHANNEL);
        let creator = *lifecycle.process_handle_table(execution.process())?
            .resolve(request.target, HandleType::Process, required)?;
        if creator.object != execution.process() || creator.is_borrowed() {
            return Err(KernelStatus::OperationDenied);
        }
        creator.grant.permits(required, now, 1,
            lifecycle.live_process_revocation(execution.process())?).map_err(map_grant_use_error)?;
        let caller = lifecycle.sealed_caller(execution.process())?;
        let owner = crate::lifecycle::ChargeOwner { subject: caller.subject,
            workspace: caller.workspace.workspace, package_instance: caller.package_instance };
        let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
        let arena = objects.byte_channels_mut();
        let (source_stamp, sink_stamp) = arena.next_pair_revocations()?;
        let bounds = |rights| security::GrantBounds::new(Rights::from_bits(rights),
            creator.grant.bounds.deadline, creator.grant.bounds.operation_budget_ceiling,
            creator.grant.bounds.delegation_depth);
        let (source, sink) = arena.create_charged_owned(
            lifecycle.process_handle_table_mut(execution.process())?,
            &mut *core::ptr::addr_of_mut!((*target).waits), owner,
            security::GrantCeiling::new(bounds(BYTE_SOURCE_KNOWN_RIGHTS), source_stamp),
            security::GrantCeiling::new(bounds(BYTE_SINK_KNOWN_RIGHTS), sink_stamp))?;
        Ok(TrapResultWords { words: [KernelStatus::Success as u64, source.raw(), sink.raw(), 0] })
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_byte_io(
        target: *mut Self, execution: &FormalFirstVuExecution, request: CapInvokeRequest,
    ) -> Result<TrapResultWords, KernelStatus> {
        Self::validate_formal_current_execution(target, execution)?;
        let kind = request.target.decode().ok_or(KernelStatus::InvalidHandle)?.kind;
        if !matches!(kind, HandleType::ByteSource | HandleType::ByteSink) {
            return Err(KernelStatus::WrongHandleType);
        }
        if request.control.mode() != InvokeMode::Blocking
            || request.control.attachment_count() != 0 || request.descriptor != RawHandle::INVALID
            || request.deadline != shared::kernel_abi::AbsoluteDeadline::new(0, 0)
        { return Err(KernelStatus::InvalidDescriptor); }
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let table = lifecycle.process_handle_table(execution.process())?;
        let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        if request.control.operation() == shared::kernel_abi::META_OPERATION_CLOSE {
            if request.control.inline_count() != 0 || request.inline_words != [0; 2] {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let object = table.resolve(request.target, kind, Rights::NONE)?.object;
            objects.preflight_release_with_wait_core(object, 1, waits)?;
            let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
            let mut ipc = IpcAuthority::new(&mut *core::ptr::addr_of_mut!((*target).endpoints),
                &mut *core::ptr::addr_of_mut!((*target).invocations),
                &mut *core::ptr::addr_of_mut!((*target).replies), waits);
            lifecycle.process_handle_table_mut(execution.process())?
                .close(request.target, &mut ipc.object_router(objects))?;
            return Ok(TrapResultWords { words: [KernelStatus::Success as u64, 0, 0, 0] });
        }
        if request.control.operation() != BYTE_SOURCE_OPERATION_READ
            || request.control.inline_count() != 2 {
            return Err(KernelStatus::UnsupportedOperation);
        }
        let now = Self::formal_boot_now(target)?;
        let capability = *table.resolve(request.target, kind, Rights::from_bits(1))?;
        capability.grant.permits(Rights::from_bits(1), now, 1,
            objects.current_revocation(capability.object)?).map_err(map_grant_use_error)?;
        let requested = usize::try_from(request.inline_words[1])
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        let arena = objects.byte_channels_mut();
        let (copied, _, _) = arena.io_plan(capability.object, requested)?;
        let result = if kind == HandleType::ByteSink {
            let mut input = Zeroizing::new([0u8; PRODUCTION_CONTROL_BUFFER_BYTES]);
            if copied != 0 {
                let permit = lifecycle.prepare_current_user_range(request.inline_words[0], copied,
                    crate::lifecycle::CurrentUserAccess::Read)?;
                crate::uaccess::copy_from_current_user(permit, &mut input[..copied])?;
            }
            arena.write_prepared(waits, capability.object, requested, &input[..copied])?.0
        } else {
            let permit = if copied == 0 { None } else {
                Some(lifecycle.prepare_current_user_range(request.inline_words[0], copied,
                    crate::lifecycle::CurrentUserAccess::Write)?)
            };
            arena.read(waits, capability.object, requested, |first, second| {
                if let Some(permit) = permit.as_ref() {
                    crate::uaccess::copy_to_current_user_part(permit, 0, first)?;
                    crate::uaccess::copy_to_current_user_part(permit, first.len(), second)?;
                }
                Ok(())
            })?.0
        };
        let [kind, count, sequence] = result.to_result_words();
        Ok(TrapResultWords { words: [KernelStatus::Success as u64, kind, count, sequence] })
    }

    pub(crate) unsafe fn formal_wait_uses_local_io(
        target: *mut Self, execution: &FormalFirstVuExecution, request: WaitControlRequest,
    ) -> Result<bool, KernelStatus> {
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let content = matches!(lifecycle.start_fact(execution.process())?.context.subject,
            ExecutionSubject::System { .. });
        let local_io = |kind| matches!(kind, HandleType::ByteSource | HandleType::ByteSink)
            || (content && kind == HandleType::Device);
        match request.arguments {
            WaitArguments::One { target, .. } => Ok(target.decode().is_some_and(|parts|
                local_io(parts.kind))),
            WaitArguments::Many { spec_count, spec_buffer } if spec_count != 0 => {
                if spec_count > MAX_WAIT_SPECS { return Err(KernelStatus::InvalidDescriptor); }
                let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
                let table = lifecycle.process_handle_table(execution.process())?;
                let capability = table.resolve(spec_buffer, HandleType::Buffer, BUFFER_READ)?;
                let objects = &*core::ptr::addr_of!((*target).objects);
                let count = spec_count as usize * shared::kernel_abi::WaitSpec::BYTE_LEN;
                if objects.buffer_len(capability.object)? < count {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                let mut bytes = [0u8; MAX_WAIT_SPECS as usize * shared::kernel_abi::WaitSpec::BYTE_LEN];
                objects.read_buffer_exact(capability.object, &mut bytes[..count])?;
                Ok(bytes[..count].chunks_exact(shared::kernel_abi::WaitSpec::BYTE_LEN).any(|wire|
                    shared::kernel_abi::WaitSpec::from_le_bytes(wire.try_into().expect("exact wire chunk"))
                        .target.decode().is_some_and(|parts| local_io(parts.kind))))
            }
            _ => Ok(false),
        }
    }

    /// Reserve the original current -> Ready/idle AS edge before WaitCore registers anything.
    pub(crate) unsafe fn preflight_formal_byte_wait_target(
        target: *mut Self, execution: &FormalFirstVuExecution,
        scheduler_target: Option<(ObjectRef, ObjectRef, usize)>,
    ) -> Result<(Option<StartFact>, PreparedAddressSpaceSwitch), KernelStatus> {
        Self::validate_formal_current_execution(target, execution)?;
        if let Some((process, thread, satp)) = scheduler_target {
            let (start, address_space) = Self::preflight_formal_active_wait_target(
                target, execution, process, thread, satp)?;
            return Ok((Some(start), address_space));
        }
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let start = lifecycle.start_fact(execution.process())?;
        let old = ObjectRef::new(HandleType::AddressSpace, start.address_space.slot,
            start.address_space.generation).ok_or(KernelStatus::StalePermit)?;
        let hart = lifecycle.current_formal_virtual_hart(execution)?;
        Ok((None, lifecycle.preflight_address_space_switch(Some(old), None, hart)?))
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_byte_wait(
        target: *mut Self, execution: &FormalFirstVuExecution, request: WaitControlRequest,
        target_start: Option<StartFact>, address_space: PreparedAddressSpaceSwitch,
    ) -> Result<FormalOrdinaryWaitCommit, KernelStatus> {
        Self::validate_formal_current_execution(target, execution)?;
        #[cfg(feature = "c4-memory-import")]
        if matches!(request.arguments, WaitArguments::One { target, .. }
            if target == shared::uart_driver::device_handle())
            && matches!((&*core::ptr::addr_of!((*target).lifecycle))
                .start_fact(execution.process())?.context.subject, ExecutionSubject::System { .. })
        {
            Self::progress_formal_ordinary_uart_activation(target, execution.process(),
                Self::formal_boot_now(target)?)?;
        }
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let table = lifecycle.process_handle_table(execution.process())?;
        let objects = &*core::ptr::addr_of!((*target).objects);
        let validate_device = |raw: RawHandle| -> Result<(), KernelStatus> {
            if raw.decode().is_some_and(|parts| parts.kind == HandleType::Device) {
                let capability = table.resolve(raw, HandleType::Device, Rights::NONE)?;
                crate::device_gateway::validate_live_driver(lifecycle, objects,
                    execution.process(), capability.object)?;
            }
            Ok(())
        };
        match request.arguments {
            WaitArguments::One { target, .. } => validate_device(target)?,
            WaitArguments::Many { spec_count, spec_buffer } if spec_count != 0 => {
                if spec_count > MAX_WAIT_SPECS { return Err(KernelStatus::InvalidDescriptor); }
                let capability = table.resolve(spec_buffer, HandleType::Buffer, BUFFER_READ)?;
                let count = spec_count as usize * shared::kernel_abi::WaitSpec::BYTE_LEN;
                if objects.buffer_len(capability.object)? < count {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                let mut bytes = [0u8; MAX_WAIT_SPECS as usize * shared::kernel_abi::WaitSpec::BYTE_LEN];
                objects.read_buffer_exact(capability.object, &mut bytes[..count])?;
                for wire in bytes[..count].chunks_exact(shared::kernel_abi::WaitSpec::BYTE_LEN) {
                    validate_device(shared::kernel_abi::WaitSpec::from_le_bytes(
                        wire.try_into().expect("exact wait wire")).target)?;
                }
            }
            _ => {},
        }
        let thread = ThreadKey::new(execution.thread().slot, execution.thread().generation)
            .ok_or(KernelStatus::StalePermit)?;
        let now = Self::formal_boot_now(target)?;
        let mut ipc = IpcAuthority::new(&mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).replies),
            &mut *core::ptr::addr_of_mut!((*target).waits));
        commit_formal_ordinary_invocation_wait_with_ipc(table, objects, &mut ipc, thread,
            request, now, Some(address_space), target_start)
    }
}
