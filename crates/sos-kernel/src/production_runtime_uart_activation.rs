//! The reviewed ordinary UART policy joins its original live launch and Device generation owner.
//! Native waits observe the installed handle; they carry no activation authority or permit id.
use super::*;
use crate::device::DeviceActivationPolicyReceipt;
use security::GrantCeiling;

impl<PUB> ProductionRuntimeAuthority<PUB>
where PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    pub(crate) unsafe fn progress_formal_ordinary_uart_activation(
        target: *mut Self, process: ObjectRef, now: Deadline,
    ) -> Result<bool, KernelStatus> {
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let start = lifecycle.start_fact(process)?;
        let Some((birth, Some(parent))) = lifecycle.ordinary_live_namespace_birth(process, start.lifecycle_epoch)?
            else { return Err(KernelStatus::OperationDenied) };
        if !shared::uart_driver::matches_initial_plan(birth.plan) {
            return Err(KernelStatus::OperationDenied);
        }
        Self::preflight_ordinary_live_runtime_owner(target, &start, None)?;
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        if ledger.phase() != BootGenerationPhase::Active
            || !ledger.runtime_local_source_identity()?.is_some_and(|source| source.is_system())
        { return Err(KernelStatus::ProcessExiting); }
        let policy = ledger.runtime_ordinary_device_policy()?.ok_or(KernelStatus::OperationDenied)?;
        if birth.checked_target.is_none() || birth.checked_target != ledger.runtime_ordinary_uart_target()? {
            return Err(KernelStatus::OperationDenied);
        }
        if policy.device_class != shared::device_gateway::DeviceClass::Uart
            || policy.grant_rights != shared::uart_driver::UART_DEVICE_RIGHTS
            || !policy.is_well_formed()
        { return Err(KernelStatus::OperationDenied); }
        let source = lifecycle.start_fact(birth.source_owner)?;
        let (source_blueprint, source_receipt) = ledger.active_started_root_runtime_facts(source)?;
        if source_blueprint.root_index != shared::boot_policy::M1_SYSTEM_ROOT_COUNT - 1
            || source_blueprint.entry_contract != shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID
            || source_receipt.generation() != ledger.active_runtime_generation()?
            || source.context.workspace != start.context.workspace
            || lifecycle.system_launch_issuer_revocation(birth.source_owner, parent.issuer())?.epoch
                != u64::from(parent.revocation_epoch())
        { return Err(KernelStatus::StalePermit); }
        let endpoints = &*core::ptr::addr_of!((*target).endpoints);
        let binding = endpoints.namespace_binding(birth.namespace)?;
        let table = lifecycle.process_handle_table(process)?;
        let namespace = table.resolve(shared::uart_driver::initial_handles()[1], HandleType::Namespace,
            Rights::from_bits(birth.plan.namespace_rights()))?;
        let assembly = match start.context.subject {
            ExecutionSubject::System { assembly, package_instance }
                if package_instance == start.context.package_instance => assembly,
            _ => return Err(KernelStatus::OperationDenied),
        };
        if namespace.object != birth.namespace || namespace.grant != birth.grant
            || namespace.is_borrowed() || binding.owner != birth.source_owner
            || binding.target != process || binding.boot_generation != ledger.active_runtime_generation()?
            || binding.assembly_revision != assembly.raw()
            || binding.package_instance != start.context.package_instance.raw()
            || start.issuer != (PermitIssuer::Assembler { assembly })
        { return Err(KernelStatus::StalePermit); }
        let driver = lifecycle.device_activation_principal(process)?;
        let resource_service = lifecycle.device_activation_principal(birth.source_owner)?;
        let owner = (&mut *core::ptr::addr_of_mut!((*target).device_generation)).get_mut()?;
        if owner.generation() != ledger.active_runtime_generation()? { return Err(KernelStatus::StalePermit); }
        let (operations, gateway, permits) = owner.activation_parts();
        let permit = if let Some(permit) = permits.for_driver(process, start.lifecycle_epoch) {
            if let Ok(outcome) = permits.consumed(permit) {
                return Ok(outcome.handle == shared::uart_driver::device_handle());
            }
            if permits.prepared(permit, birth.source_owner).is_err() {
                return Err(KernelStatus::ProviderDead);
            }
            permit
        } else {
            let resolution = match gateway.resolve_resource(policy.platform_resource_digest) {
                Ok(resolution) => resolution,
                Err(KernelStatus::ProviderDead | KernelStatus::WouldBlock) => return Ok(false),
                Err(status) => return Err(status),
            };
            if resolution.class() != policy.device_class || resolution.isolation() != policy.isolation
                || resolution.interface_revision() != shared::device_gateway::DEVICE_INTERFACE_REVISION
            { return Err(KernelStatus::StalePermit); }
            let receipt = DeviceActivationPolicyReceipt::from_trusted_policy(resource_service,
                policy.activation_policy_revision).ok_or(KernelStatus::InvalidDescriptor)?;
            let grant = GrantCeiling::new(GrantBounds::new(Rights::from_bits(policy.grant_rights),
                Deadline::new(birth.plan.deadline().ticks, birth.plan.deadline().clock_epoch), 1, 0),
                minted_revocation(now));
            let permit = permits.seal_resolved(operations, receipt, driver, resolution, grant)?;
            // The private permit now owns any subsequent ambiguous gateway operation. D90
            // cannot release this Process before the same Device pipeline closes that owner.
            (&mut *core::ptr::addr_of_mut!((*target).lifecycle))
                .require_device_activation_reclaim(driver)
                .expect("the same live activation gate retained the driver principal");
            permit
        };
        let result = crate::device_gateway::activate_device(gateway, permits,
            &mut *core::ptr::addr_of_mut!((*target).lifecycle),
            &mut *core::ptr::addr_of_mut!((*target).objects),
            &mut *core::ptr::addr_of_mut!((*target).waits), permit, birth.source_owner, now,
            Some(shared::uart_driver::device_handle()));
        match result {
            Ok(outcome) if outcome.handle == shared::uart_driver::device_handle() => Ok(true),
            Ok(_) => unreachable!("the original activation preflight fixed slot six"),
            Err(KernelStatus::ProviderDead | KernelStatus::WouldBlock) => Ok(false),
            Err(status) => {
                if let Ok(activation) = permits.prepared(permit, birth.source_owner) {
                    gateway.abort_unpublished_activation(activation)?;
                    permits.abort(permit)?;
                    (&mut *core::ptr::addr_of_mut!((*target).lifecycle))
                        .complete_aborted_device_activation(permits, permit,
                            (&*core::ptr::addr_of!((*target).objects)).devices())?;
                }
                Err(status)
            }
        }
    }

    /// The original Device resource pipeline closes a pending acquire before its D90 receipt.
    pub(crate) unsafe fn progress_ordinary_uart_activation_reclaim(
        target: *mut Self,
    ) -> Result<bool, KernelStatus> {
        let owner = match (&mut *core::ptr::addr_of_mut!((*target).device_generation)).get_mut() {
            Ok(owner) => owner,
            Err(KernelStatus::WrongState) => return Ok(false),
            Err(status) => return Err(status),
        };
        let Some((permit, activation)) = owner.unpublished_activation() else { return Ok(false) };
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let driver_live = lifecycle.device_activation_principal(activation.driver.caller.process) == Ok(activation.driver);
        if ledger.phase() == BootGenerationPhase::Active && driver_live
            && lifecycle.device_activation_principal(activation.resource_service.caller.process) == Ok(activation.resource_service)
        { return Ok(false); }
        let (_, gateway, permits) = owner.activation_parts();
        if driver_live && permits.aborted(permit).is_ok() { return Ok(false); }
        let termination = if driver_live { None } else {
            let term = lifecycle.termination_fact(activation.driver.caller.process)?;
            let next = lifecycle.prepare_reclaim_step(term.process, term.exit)?;
            Some((term, next))
        };
        gateway.abort_unpublished_activation(activation)?;
        permits.abort(permit)?;
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        lifecycle.complete_aborted_device_activation(permits, permit,
            (&*core::ptr::addr_of!((*target).objects)).devices())?;
        if let Some((term, next)) = termination {
            lifecycle.commit_reclaim_step(term.process, term.exit, next);
            permits.close(permit)?;
        }
        Ok(true)
    }
}
