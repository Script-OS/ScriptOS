//! Ordinary Endpoint production in the original StartPermit, Endpoint and policy owners.
use super::*;
use security::GrantCeiling;
use crate::endpoint::{EndpointPublication, OrdinaryEndpointRecord, PreparedBootEndpointPublication,
    TrampolineId};
use shared::invocation_policy::{InvocationPolicyRuleProfile, INVOCATION_POLICY_RULE_CANONICAL_BYTES,
    MAX_INVOCATION_POLICY_RULES_PER_SET};
use shared::ordinary_endpoint::{CreateEndpointRequest, CREATE_ENDPOINT_DESCRIPTOR_BYTES};

// The formal runtime holds one mutation gate. These temporary bytes never become an object or
// a second policy registry; the complete set is copied before any producer mutation.
#[cfg(target_arch = "riscv64")]
static mut POLICY_RULES: [MaybeUninit<InvocationPolicyRuleProfile>; MAX_INVOCATION_POLICY_RULES_PER_SET] =
    [MaybeUninit::uninit(); MAX_INVOCATION_POLICY_RULES_PER_SET];

pub(super) type ProductionIpcObjects<'a, O> = crate::ipc_core::IpcObjectRouter<'a, O,
    PRODUCTION_ENDPOINTS, PRODUCTION_ENDPOINT_QUEUE_UNITS, PRODUCTION_INVOCATIONS,
    PRODUCTION_REPLIES, PRODUCTION_THREAD_SLOTS, PRODUCTION_WAIT_SOURCES,
    PRODUCTION_WAIT_REGISTRATIONS>;

impl<PUB> ProductionRuntimeAuthority<PUB>
where PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS> {
    #[cfg(any(test, target_arch = "riscv64"))]
    fn service_reference_provider_source(life: &ProductionLifeAuthority<PUB>, provider: ObjectRef)
        -> Result<shared::caller_source::CallerSource, KernelStatus> {
        life.sealed_caller(provider)?;
        let start = life.start_fact(provider)?;
        let (birth, _) = life.ordinary_live_namespace_birth(provider, start.lifecycle_epoch)?
            .ok_or(KernelStatus::OperationDenied)?;
        let (source, instance) = birth.checked_target.ok_or(KernelStatus::OperationDenied)?;
        shared::caller_source::CallerSource::new(source, instance).ok_or(KernelStatus::StalePermit)
    }

    /// Mechanical provider object references share the original Endpoint and table gate.
    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn dispatch_formal_service_reference(target: *mut Self,
        execution: &FormalFirstVuExecution, request: CapInvokeRequest, now: Deadline,
    ) -> Result<TrapResultWords, KernelStatus> {
        use shared::kernel_abi::{ENDPOINT_OPERATION_MINT_SERVICE_REFERENCE as MINT,
            SERVICE_REFERENCE_OPERATION_RESOLVE as RESOLVE, SERVICE_REFERENCE_OPERATION_REVOKE as REVOKE,
            ServiceReferenceMint, ServiceReferenceResolve,
            SERVICE_REFERENCE_MINT_BYTES, SERVICE_REFERENCE_RESOLVE_BYTES};
        let start = Self::validate_formal_current_execution(target, execution)?;
        let caller_scope=if request.control.operation()==MINT&&request.control.inline_count()==2
            &&RawHandle::from_raw_unchecked(request.inline_words[0]).decode().is_some_and(|p|p.kind==HandleType::Reply){
            Some(Self::live_reply_user_scope(target,start.process(),RawHandle::from_raw_unchecked(request.inline_words[0]),RawHandle::from_raw_unchecked(request.inline_words[1]),now)?)
        }else{None};
        let life = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        if request.control.operation() == MINT {
            Self::service_reference_provider_source(life, start.process())?;
        }
        let table = life.process_handle_table_mut(start.process())?;
        let mut endpoints = EndpointAuthority::new(&mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).waits));
        let operation = request.control.operation();
        if matches!(operation, shared::kernel_abi::META_OPERATION_CLOSE
            | shared::kernel_abi::META_OPERATION_RESTRICT | shared::kernel_abi::META_OPERATION_DUPLICATE) {
            table.resolve(request.target, HandleType::ServiceReference, Rights::NONE)?;
            let mut objects = endpoints.namespace_objects(&mut *core::ptr::addr_of_mut!((*target).objects));
            return Ok(crate::capability::dispatch_cap_invoke(table, &mut objects, request, now));
        }
        if operation == REVOKE {
            if request.control.mode() != InvokeMode::Blocking || request.control.inline_count() != 0
                || request.control.attachment_count() != 0 || request.inline_words != [0; 2]
                || request.descriptor != RawHandle::INVALID || request.deadline != AbsoluteDeadline::new(0, 0) {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let reference = table.resolve(request.target, HandleType::ServiceReference, Rights::NONE)?.object;
            endpoints.revoke_service_reference(reference, start.process())?;
            return Ok(TrapResultWords { words: [0; 4] });
        }
        if request.control.mode() != InvokeMode::Blocking || request.control.attachment_count() != 0
            || request.deadline.clock_epoch == 0 { return Err(KernelStatus::InvalidDescriptor); }
        if request.deadline.clock_epoch != now.clock_epoch { return Err(KernelStatus::ClockEpochMismatch); }
        if request.deadline.ticks <= now.ticks { return Err(KernelStatus::DeadlineExceeded); }
        if operation == MINT {
            if !matches!(request.control.inline_count(),0|2)
                || (request.control.inline_count()==0 && request.inline_words!=[0;2])
                || (request.control.inline_count()==2 && request.inline_words[0]==0)
                || request.descriptor == RawHandle::INVALID { return Err(KernelStatus::InvalidDescriptor); }
            let provider = *table.resolve(request.target, HandleType::Endpoint,
                crate::endpoint::ENDPOINT_RECEIVE)?;
            provider.grant.permits(crate::endpoint::ENDPOINT_RECEIVE, now, 0,
                endpoints.current_revocation(provider.object)?).map_err(map_grant_use_error)?;
            let end = Deadline::new(request.deadline.ticks, request.deadline.clock_epoch);
            if end.clock_epoch != now.clock_epoch || end.clock_epoch != provider.grant.bounds.deadline.clock_epoch {
                return Err(KernelStatus::ClockEpochMismatch);
            }
            if end.ticks <= now.ticks || end.ticks > provider.grant.bounds.deadline.ticks {
                return Err(KernelStatus::DeadlineExceeded);
            }
            let objects = &*core::ptr::addr_of!((*target).objects);
            let descriptor = *table.resolve(request.descriptor, HandleType::Buffer, BUFFER_READ)?;
            descriptor.grant.permits(BUFFER_READ, now, 0, objects.current_revocation(descriptor.object)?)
                .map_err(map_grant_use_error)?;
            if objects.buffer_len(descriptor.object)? != SERVICE_REFERENCE_MINT_BYTES { return Err(KernelStatus::InvalidDescriptor); }
            let mut bytes = [0; SERVICE_REFERENCE_MINT_BYTES];
            objects.read_buffer_exact(descriptor.object, &mut bytes)?;
            let mint = ServiceReferenceMint::decode(&bytes).ok_or(KernelStatus::InvalidDescriptor)?;
            if table.available() == 0 { return Err(KernelStatus::HandleTableFull); }
            let reference = if request.control.inline_count()==2 {
                let condition=RawHandle::from_raw_unchecked(request.inline_words[0]);
                if condition.decode().is_some_and(|p|p.kind==HandleType::Reply){
                    let scope=caller_scope.ok_or(KernelStatus::OperationDenied)?;
                    if mint.facts[..3]!=scope.words()[..3]||end.clock_epoch!=scope.clock_epoch||end.ticks>scope.expires{return Err(KernelStatus::OperationDenied);}
                    endpoints.mint_service_reference(provider.object,start.process(),mint.local_key,mint.interface_id,mint.facts)?
                }else{
                if request.inline_words[1]==0{return Err(KernelStatus::InvalidDescriptor);}
                let required=Rights::from_bits(request.inline_words[1]);
                let source=*table.resolve(RawHandle::from_raw_unchecked(request.inline_words[0]),
                    HandleType::ServiceReference,required)?;
                source.grant.permits(required,now,0,endpoints.current_revocation(source.object)?)
                    .map_err(map_grant_use_error)?;
                if end.clock_epoch!=source.grant.bounds.deadline.clock_epoch {return Err(KernelStatus::ClockEpochMismatch);}
                // Source authority is an admission condition at now, not the child's issuer.
                // The actual provider grant still bounds the independently minted child end.
                endpoints.mint_service_reference_if_live(provider.object,start.process(),source.object,
                    mint.local_key,mint.interface_id,mint.facts)?
                }
            } else {
                endpoints.mint_service_reference(provider.object,start.process(),mint.local_key,mint.interface_id,mint.facts)?
            };
            let revocation = endpoints.current_revocation(reference).expect("fresh provider reference");
            let handle = table.issue(reference, GrantCeiling::new(GrantBounds::new(
                Rights::from_bits(mint.rights), end, mint.operation_budget_ceiling, mint.delegation_depth), revocation))
                .expect("one source table slot checked in this same gate");
            Ok(TrapResultWords { words: [0, handle.raw(), 0, 0] })
        } else if operation == shared::kernel_abi::SERVICE_REFERENCE_OPERATION_RESOLVE_ENVIRONMENT_VIEW {
            if request.control.inline_count()!=2||request.inline_words[0]!=shared::environment_service::VIEW_READ||request.inline_words[1]==0||request.descriptor!=RawHandle::INVALID{return Err(KernelStatus::InvalidDescriptor);}
            let reference=*table.resolve(request.target,HandleType::ServiceReference,Rights::from_bits(shared::environment_service::VIEW_READ))?;
            reference.grant.permits(Rights::from_bits(shared::environment_service::VIEW_READ),now,0,endpoints.current_revocation(reference.object)?).map_err(map_grant_use_error)?;
            let(provider,key,facts)=endpoints.resolve_service_reference(reference.object,shared::environment_service::VIEW_INTERFACE)?;
            let expected=(&*core::ptr::addr_of!((*target).boot_generation)).runtime_ordinary_environment_target()?.ok_or(KernelStatus::OperationDenied)?;
            if Self::service_reference_provider_source(life,provider)?!=shared::caller_source::CallerSource::new(expected.0,expected.1).ok_or(KernelStatus::StalePermit)?{return Err(KernelStatus::OperationDenied);}
            let mut bytes=[0;shared::kernel_abi::SERVICE_REFERENCE_FACT_BYTES];for(out,word)in bytes.chunks_exact_mut(8).zip(facts){out.copy_from_slice(&word.to_le_bytes());}
            let write=life.prepare_current_user_range(request.inline_words[1],bytes.len(),crate::lifecycle::CurrentUserAccess::Write)?;crate::uaccess::copy_to_current_user(write,&bytes)?;
            if (facts[2]>>32)!=u64::from(reference.grant.bounds.deadline.clock_epoch)||reference.grant.bounds.deadline.clock_epoch!=now.clock_epoch{return Err(KernelStatus::ClockEpochMismatch);}
            Ok(TrapResultWords{words:[0,key,bytes.len()as u64,reference.grant.bounds.deadline.ticks]})
        } else if operation == RESOLVE {
            if request.control.inline_count() != 2 || request.inline_words[1] == 0
                || request.inline_words[1].checked_add(shared::kernel_abi::SERVICE_REFERENCE_FACT_BYTES as u64).is_none()
                || request.descriptor == RawHandle::INVALID { return Err(KernelStatus::InvalidDescriptor); }
            let reference = *table.resolve(request.target, HandleType::ServiceReference,
                Rights::from_bits(request.inline_words[0]))?;
            reference.grant.permits(Rights::from_bits(request.inline_words[0]), now, 0,
                endpoints.current_revocation(reference.object)?).map_err(map_grant_use_error)?;
            let objects = &*core::ptr::addr_of!((*target).objects);
            let descriptor = *table.resolve(request.descriptor, HandleType::Buffer, BUFFER_READ)?;
            descriptor.grant.permits(BUFFER_READ, now, 0, objects.current_revocation(descriptor.object)?)
                .map_err(map_grant_use_error)?;
            if objects.buffer_len(descriptor.object)? != SERVICE_REFERENCE_RESOLVE_BYTES { return Err(KernelStatus::InvalidDescriptor); }
            let mut bytes = [0; SERVICE_REFERENCE_RESOLVE_BYTES];
            objects.read_buffer_exact(descriptor.object, &mut bytes)?;
            let expected = ServiceReferenceResolve::decode(&bytes).ok_or(KernelStatus::InvalidDescriptor)?;
            let (provider, key, facts) = endpoints.resolve_service_reference(reference.object, expected.interface_id)?;
            if Self::service_reference_provider_source(life, provider)? != expected.issuer {
                return Err(KernelStatus::OperationDenied);
            }
            let mut bytes = [0; shared::kernel_abi::SERVICE_REFERENCE_FACT_BYTES];
            for (out, word) in bytes.chunks_exact_mut(8).zip(facts) { out.copy_from_slice(&word.to_le_bytes()); }
            let write = life.prepare_current_user_range(request.inline_words[1], bytes.len(),
                crate::lifecycle::CurrentUserAccess::Write)?;
            crate::uaccess::copy_to_current_user(write, &bytes)?;
            Ok(TrapResultWords { words: [0, key, bytes.len() as u64, 0] })
        } else { Err(KernelStatus::UnsupportedOperation) }
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_endpoint_birth(target: *mut Self,
        execution: &FormalFirstVuExecution, request: CapInvokeRequest,
    ) -> Result<TrapResultWords, KernelStatus> {
        shared::ordinary_endpoint::validate_request(request)?;
        let (assembler, _, _, _) = Self::current_namespace_provider(target, execution)?;
        let now = Self::formal_boot_now(target)?;
        let life = &*core::ptr::addr_of!((*target).lifecycle);
        let objects = &*core::ptr::addr_of!((*target).objects);
        let table = life.process_handle_table(assembler.process)?;
        let descriptor = table.resolve(request.descriptor, HandleType::Buffer, BUFFER_READ)?;
        descriptor.grant.permits(BUFFER_READ, now, 0, objects.current_revocation(descriptor.object)?)
            .map_err(map_grant_use_error)?;
        if objects.buffer_len(descriptor.object)? != CREATE_ENDPOINT_DESCRIPTOR_BYTES {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut header = [0; CREATE_ENDPOINT_DESCRIPTOR_BYTES];
        objects.read_buffer_exact(descriptor.object, &mut header)?;
        let create = CreateEndpointRequest::decode_descriptor(&header)
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        life.validate_current_formal_execution(execution)?;
        let rules = core::ptr::addr_of_mut!(POLICY_RULES).cast::<MaybeUninit<InvocationPolicyRuleProfile>>();
        // One canonical rule is 304B, below the original 480B uaccess proof bound. Decode the
        // complete set in this same live Assembler gate before any producer mutation.
        for index in 0..create.policy_rule_count as usize {
            let mut bytes = [0; INVOCATION_POLICY_RULE_CANONICAL_BYTES];
            let address = create.policy_va + (index * INVOCATION_POLICY_RULE_CANONICAL_BYTES) as u64;
            let read = life.prepare_current_user_range(address, bytes.len(),
                crate::lifecycle::CurrentUserAccess::Read)?;
            crate::uaccess::copy_from_current_user(read, &mut bytes)?;
            let profile = shared::invocation_policy::decode_invocation_policy_rule(&bytes)
                .ok_or(KernelStatus::InvalidDescriptor)?;
            rules.add(index).write(MaybeUninit::new(profile));
        }
        let profiles = core::slice::from_raw_parts(rules.cast::<InvocationPolicyRuleProfile>(),
            create.policy_rule_count as usize);
        Self::dispatch_formal_endpoint_birth_with_profiles(target, execution, request, create, profiles, now)
    }

    pub(crate) unsafe fn dispatch_formal_endpoint_birth_with_profiles(target: *mut Self,
        execution: &FormalFirstVuExecution, request: CapInvokeRequest, create: CreateEndpointRequest,
        profiles: &[InvocationPolicyRuleProfile], now: Deadline,
    ) -> Result<TrapResultWords, KernelStatus> {
        shared::ordinary_endpoint::validate_request(request)?;
        create.encode_descriptor().ok_or(KernelStatus::InvalidDescriptor)?;
        if profiles.len() != create.policy_rule_count as usize
            || !shared::invocation_policy::invocation_policy_rules_are_canonical(profiles)
            || create.queue_capacity > 4 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let (assembler, _, _, _) = Self::current_namespace_provider(target, execution)?;
        let life = &*core::ptr::addr_of!((*target).lifecycle);
        let source = life.process_handle_table(assembler.process)?;
        let permit = source.resolve(request.target, HandleType::StartPermit, Rights::NONE)?.object;
        Self::validate_ordinary_permit_retained_owner(target, permit)?;
        let birth = life.ordinary_namespace_birth(permit)?.ok_or(KernelStatus::OperationDenied)?;
        let (source_id, instance) = birth.checked_target.ok_or(KernelStatus::OperationDenied)?;
        let plan = birth.plan;
        if request.deadline.clock_epoch!=plan.deadline().clock_epoch || request.deadline.ticks>plan.deadline().ticks { return Err(KernelStatus::InvalidDescriptor); }
        let end = Deadline::new(plan.deadline().ticks, plan.deadline().clock_epoch);
        if now.clock_epoch != end.clock_epoch { return Err(KernelStatus::ClockEpochMismatch); }
        if now.ticks >= end.ticks { return Err(KernelStatus::DeadlineExceeded); }
        let spec = (0..plan.extra_count()).filter_map(|i| plan.extra(i))
            .find(|spec| spec.slot == create.target_slot).ok_or(KernelStatus::OperationDenied)?;
        let receive = shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE;
        let wait = shared::kernel_abi::ENDPOINT_RIGHT_WAIT_RECEIVE;
        if spec.kind != HandleType::Endpoint || spec.rights & receive == 0
            || spec.rights & !(receive | wait) != 0 { return Err(KernelStatus::OperationDenied); }
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let pm = ledger.root_materialization_receipt(shared::system_boot::C3_PM_ROOT_INDEX as usize)
            .map_err(published_root_closure_status)?;
        let pm_start = life.start_fact(pm.process())?;
        ledger.active_started_root_runtime_facts(pm_start)?;
        let pm_raw = formal_provider_endpoint_contract(ledger, pm.root_index())
            .ok_or(KernelStatus::OperationDenied)?.0;
        let pm_cap = life.process_handle_table(pm.process())?.resolve(pm_raw,
            HandleType::Endpoint, canonical_mm_provider_wait_rights())?;
        let proof = life.preflight_ordinary_start_permit_ipc_move(source, request.target,
            assembler, pm_cap.object, permit)?;
        let prepared = life.ordinary_prepared_publication_context(&proof, assembler)?;
        let context = prepared.context();
        let mut hash = blake3::Hasher::new();
        hash.update(b"ScriptOS Ordinary Provider Policy v1\0");
        hash.update(&source_id); hash.update(&instance.to_le_bytes());
        hash.update(&create.target_slot.to_le_bytes());
        let PermitIssuer::Assembler { assembly } = prepared.issuer() else { unreachable!() };
        hash.update(&assembly.raw().to_le_bytes());
        // Lookup identity only. The registry's full digest and exact canonical comparison own
        // policy identity, including collisions; failed incarnations reuse the same sealed set.
        let policy_id = u64::from_le_bytes(hash.finalize().as_bytes()[..8].try_into().unwrap()).max(1);
        let publication = EndpointPublication { package_instance_id: [context.package_instance.raw(), 0],
            workspace_id: [context.workspace.workspace.raw(), 0], interface_id: create.interface_id,
            interface_revision: create.interface_revision, operation_set_id: create.operation_set_id,
            invocation_policy_id: policy_id };
        let key = crate::invocation_policy::InvocationPolicySetKey::from_publication(publication);
        let existing = (&*core::ptr::addr_of!((*target).publication_permits)).ordinary_records(permit)
            .find(|record| record.record.target_slot == create.target_slot);
        if let Some(record) = existing {
            if record.provider != context.process || record.publication != publication
                || record.record.source_owner != assembler.process
                || record.record.queue_capacity != create.queue_capacity
                || record.record.client_rights != create.client_rights {
                return Err(KernelStatus::StalePermit);
            }
            let seal = (&mut *core::ptr::addr_of_mut!((*target).boot_generation))
                .install_ordinary_policy_set(prepared, key, profiles)?;
            if seal != record.policy_set { return Err(KernelStatus::StalePermit); }
            let provider = source.resolve(record.record.provider_handle, HandleType::Endpoint,
                Rights::from_bits(spec.rights))?;
            let client = source.resolve(record.record.client_handle, HandleType::Endpoint,
                Rights::from_bits(create.client_rights))?;
            if provider.object != record.endpoint || client.object != record.endpoint {
                return Err(KernelStatus::StalePermit);
            }
            return Ok(TrapResultWords { words: [0, record.record.provider_handle.raw(), record.record.client_handle.raw(), 0] });
        }
        let permits = &mut *core::ptr::addr_of_mut!((*target).publication_permits);
        if source.available() < 2 { return Err(KernelStatus::HandleTableFull); }
        if permits.available() == 0 { return Err(KernelStatus::ResourceExhausted); }
        let ledger = &mut *core::ptr::addr_of_mut!((*target).boot_generation);
        let seal = ledger.install_ordinary_policy_set(prepared, key, profiles)?;
        let mut endpoints = EndpointAuthority::new(&mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).waits));
        let endpoint = endpoints.create_unpublished(context.process, create.queue_capacity)?;
        let record = OrdinaryEndpointRecord { start_permit: permit, target_slot: create.target_slot,
            source_owner: assembler.process, provider_handle: RawHandle::INVALID,
            client_handle: RawHandle::INVALID, queue_capacity: create.queue_capacity,
            client_rights: create.client_rights };
        let publication_permit = match permits.seal_ordinary(prepared,
            ledger.invocation_policies(ledger.active_runtime_generation()?).map_err(|_| KernelStatus::StalePermit)?,
            endpoint, publication, seal, TrampolineId::new(1).unwrap(), record) {
            Ok(permit) => permit,
            Err(error) => { endpoints.release(endpoint); return Err(error); }
        };
        let revocation = endpoints.current_revocation(endpoint).expect("fresh original Endpoint");
        let life = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let table = life.process_handle_table_mut(assembler.process).expect("current source owner");
        let provider = table.issue(endpoint, GrantCeiling::new(
            GrantBounds::new(Rights::from_bits(spec.rights), end, spec.operation_budget, 0), revocation))
            .expect("two source slots checked in the same gate");
        endpoints.retain(endpoint).expect("fresh Endpoint has reference headroom");
        let client = table.issue(endpoint, GrantCeiling::new(
            GrantBounds::new(Rights::from_bits(create.client_rights), end, 1, 0), revocation))
            .expect("second source slot checked in the same gate");
        permits.bind_ordinary_sources(publication_permit, provider, client);
        Ok(TrapResultWords { words: [0, provider.raw(), client.raw(), 0] })
    }

    pub(super) unsafe fn preflight_ordinary_endpoint_publications(target: *mut Self, life: &ProductionLifeAuthority<PUB>,
        plan: &crate::lifecycle::CommitPlan,
    ) -> Result<[Option<PreparedBootEndpointPublication>; shared::namespace::MAX_INITIAL_EXTRAS], KernelStatus> {
        let mut plans = [None; shared::namespace::MAX_INITIAL_EXTRAS];
        let Some(prepared) = plan.ordinary_publication() else { return Ok(plans); };
        let birth = life.ordinary_namespace_birth(prepared.permit())?;
        let permits = &*core::ptr::addr_of!((*target).publication_permits);
        let endpoints = EndpointAuthority::new(&mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).waits));
        let mut count = 0;
        if let Some(birth) = birth {
            for spec in (0..birth.plan.extra_count()).filter_map(|i| birth.plan.extra(i))
                .filter(|spec| spec.kind == HandleType::Endpoint
                    && spec.rights & shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE != 0) {
                let record = permits.ordinary_records(prepared.permit())
                    .find(|record| record.record.target_slot == spec.slot).ok_or(KernelStatus::StalePermit)?;
                life.validate_ordinary_staged_provider(prepared, spec.slot, record.endpoint)?;
                plans[count] = Some(endpoints.preflight_ordinary_publication(permits, prepared, record)?);
                count += 1;
            }
        }
        if permits.ordinary_records(prepared.permit()).count() != count { return Err(KernelStatus::StalePermit); }
        Ok(plans)
    }

    /// Called inside the original permit's terminal gate, after lifecycle selected abort.
    pub(super) unsafe fn abort_ordinary_endpoint_publications(target: *mut Self,
        life: &mut ProductionLifeAuthority<PUB>, objects: &mut ProductionIpcObjects<'_, impl ObjectAccess>, permit: ObjectRef,
    ) {
        let permits = &mut *core::ptr::addr_of_mut!((*target).publication_permits);
        let mut records = [None; shared::namespace::MAX_INITIAL_EXTRAS];
        for (slot, record) in permits.ordinary_records(permit).enumerate() { records[slot] = Some(record); }
        for record in records.into_iter().flatten() {
            permits.abort_prepared(record.permit, record.endpoint, record.provider)
                .expect("the original abort owns this unpublished publication permit");
            objects.abort_unpublished_provider(record.endpoint, record.provider)
                .expect("unpublished provider has an empty queue and no receivers");
            if let Ok(table) = life.process_handle_table_mut(record.record.source_owner) {
                for raw in [record.record.provider_handle, record.record.client_handle] {
                    if table.resolve(raw, HandleType::Endpoint, Rights::NONE)
                        .is_ok_and(|cap| cap.object == record.endpoint) {
                        table.close(raw, objects).expect("same original source reference");
                    }
                }
            }
        }
    }
}
