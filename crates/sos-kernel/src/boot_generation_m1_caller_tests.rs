// Actual producer M1 input; HS presentation/incarnation and resident transport are Host fixtures.
// No signing, synthesized root policy, grant, runtime Reply or readiness-mask assignment.
use super::*;
use crate::production_runtime::{ProductionRuntimeAuthority as Runtime, PRODUCTION_PUBLICATION_PERMITS};
use shared::machine_generation::MachineGenerationManifest;
use shared::m1_boot_source::{M1BootSourcePolicy, M1BootSourceView};

// Same original Device transport fixture, correlated to the two manifest-approved devices.
// Resolution, lease incarnation and windows remain Host HS inputs, never actual hardware facts.
struct M1DeviceFixture {
    inner: FixtureBootDeviceGateway,
    profiles: [MachineDevicePolicyProfile; 2],
    selected: usize,
}
impl DeviceGatewayTransport for M1DeviceFixture {
    fn call(&mut self, function: DeviceGatewayFunction, args: [u64; 6]) -> [u64; 8] {
        if function == DeviceGatewayFunction::ResolveResource {
            let mut digest = [0; 32];
            for (index, word) in args[..4].iter().enumerate() {
                digest[index * 8..index * 8 + 8].copy_from_slice(&word.to_le_bytes());
            }
            self.selected = self.profiles.iter().position(|p| p.platform_resource_digest == digest)
                .expect("only original manifest device resources");
            self.inner.physical = PhysicalDeviceId::new(self.selected as u32 + 1, 1).unwrap();
            self.inner.lease = DeviceLeaseId::new(self.selected as u32 + 1, 1).unwrap();
        }
        let profile = self.profiles[self.selected];
        let mut words = self.inner.call(function, args);
        match function {
            DeviceGatewayFunction::ResolveResource => words[3] = profile.device_class as u64
                | ((profile.isolation as u64) << 16)
                | ((shared::device_gateway::DEVICE_INTERFACE_REVISION as u64) << 32),
            DeviceGatewayFunction::CommitLease | DeviceGatewayFunction::ReadLiveGrant => {
                words[6] = profile.device_class as u64 | ((profile.isolation as u64) << 16);
            }
            _ => {}
        }
        words
    }
}

pub(crate) unsafe fn ready<PUB>(target: *mut Runtime<PUB>,
    manifest: MachineGenerationManifest<'_, '_>, source: &[u8], digest: &[u8; 32],
    expected_generation_sequence: u64) -> [StartFact; 9]
where PUB: crate::lifecycle::ProcessPublicationAccess + crate::lifecycle::ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>
{
    unsafe { with_assembler_ready(target, manifest, source, digest, expected_generation_sequence, true) }
}

pub(crate) unsafe fn with_assembler_ready<PUB>(target: *mut Runtime<PUB>,
    manifest: MachineGenerationManifest<'_, '_>, source: &[u8], digest: &[u8; 32],
    expected_generation_sequence: u64, assembler_ready: bool) -> [StartFact; 9]
where PUB: crate::lifecycle::ProcessPublicationAccess + crate::lifecycle::ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>
{
    unsafe { with_assembler_ready_at_attempt(target, manifest, source, digest,
        expected_generation_sequence, assembler_ready, 1) }
}

pub(crate) unsafe fn with_assembler_ready_at_attempt<PUB>(target: *mut Runtime<PUB>,
    manifest: MachineGenerationManifest<'_, '_>, source: &[u8], digest: &[u8; 32],
    expected_generation_sequence: u64, assembler_ready: bool, boot_attempt: u64) -> [StartFact; 9]
where PUB: crate::lifecycle::ProcessPublicationAccess + crate::lifecycle::ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>
{
    unsafe { with_assembler_ready_at_attempt_inner(target, manifest, source, digest, expected_generation_sequence, assembler_ready, boot_attempt,
        #[cfg(not(target_arch = "riscv64"))] None) }
}

#[cfg(not(target_arch = "riscv64"))]
pub(crate) unsafe fn with_internal_semantic_ready_at_attempt<PUB>(target: *mut Runtime<PUB>,
    manifest: MachineGenerationManifest<'_, '_>, source: &[u8], digest: &[u8; 32],
    expected_generation_sequence: u64, assembler_ready: bool, boot_attempt: u64,
    callback: crate::boot_resident_gateway::HostResidentExchangeCallback) -> [StartFact; 9]
where PUB: crate::lifecycle::ProcessPublicationAccess + crate::lifecycle::ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>
{
    unsafe { with_assembler_ready_at_attempt_inner(target, manifest, source, digest, expected_generation_sequence, assembler_ready, boot_attempt, Some(callback)) }
}

unsafe fn with_assembler_ready_at_attempt_inner<PUB>(target: *mut Runtime<PUB>,
    manifest: MachineGenerationManifest<'_, '_>, source: &[u8], digest: &[u8; 32],
    expected_generation_sequence: u64, assembler_ready: bool, boot_attempt: u64,
    #[cfg(not(target_arch = "riscv64"))]
    internal_callback: Option<crate::boot_resident_gateway::HostResidentExchangeCallback>) -> [StartFact; 9]
where PUB: crate::lifecycle::ProcessPublicationAccess + crate::lifecycle::ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>
{
    manifest.validate().unwrap();
    let view = M1BootSourceView::parse(source,
        M1BootSourcePolicy::from_manifest(manifest, expected_generation_sequence).unwrap(), digest).unwrap();
    // These three incarnation values and the Presented page are explicitly Host HS fixtures.
    let identity = view.local_identity(true, boot_attempt, 1, 1).unwrap();
    let lease = BootBundleSourceLeaseReceipt::from_m1_local(identity);
    let authenticity = BootBundleAuthenticityReceipt::from_m1_local(identity,
        manifest.machine_policy_epoch(), view.generation_sequence()).unwrap();
    let bytes = view.system_bundle().bytes();
    let policy = ManifestBootRootPolicy::new_m1(manifest.machine_policy_epoch(), true,
        manifest.m1_boot_topology().unwrap().system().roots()).unwrap();
    let blueprint = prepare_boot_generation_materialization(verify_boot_root_plans(
        verify_authenticated_boot_bundle(bytes, authenticity).unwrap(), &policy).unwrap(), lease).unwrap().blueprint();
    assert_eq!(blueprint.root_count, 9);
    assert_eq!(blueprint.root(0).unwrap().initial_handle_count, blueprint.root_count + 2,
        "the M1 PM table contains ProcessSelf, child permits, Clock and Start endpoint");
    assert_eq!(blueprint.root(8).unwrap().initial_handle_count,
        shared::system_boot::M1_SYSTEM_ASSEMBLER_INITIAL_HANDLE_COUNT as u32,
        "the SYSTEM Assembler profile adds only the frozen slot-6/slot-7 suffix");
    let presented = BootPrivateHandoffPage::new(BootPrivateHandoffParts {
        owner: HandoffOwner::HiveBase, operation: HandoffOperation::SourcePresented,
        status: HandoffStatus::Success, sequence: 1, correlation_digest: [0; 32],
        boot_attempt: lease.boot_attempt(), physical_slot_generation: lease.physical_slot_generation(),
        source_lease_epoch: lease.source_lease_epoch(), bundle_bytes: lease.bundle_bytes(),
        generation_sequence: authenticity.generation_sequence(), trust_policy_epoch: authenticity.trust_policy_epoch(),
        m1_local_source: lease.m1_local_source(), source_window_id: 1,
        source_window_bytes: lease.bundle_bytes().next_multiple_of(4096), boot_generation: 0,
        resource_operation_floor: 9, inventory_transition_sequence: 10,
        timebase_frequency: 1_000_003,
        bundle_digest: lease.bundle_digest(), machine_policy_digest: manifest.policy_digest(),
        block_resource_digest: manifest.block_resource_digest(), inventory_digest: [0x43; 32],
        binding_digest: [0; 32], operation_digest: [0; 32], receipt_digest: [0; 32],
        failure_reason: 0, root_set_digest: [0; 32],
    }).unwrap().encode().unwrap();
    // Exclusive test gate projects disjoint fields of the initialized stable boxed aggregate.
    let ledger = unsafe { &mut *Runtime::boot_generation_ptr(target) };
    let boot = unsafe { &mut *Runtime::boot_ptr(target) };
    let resident = unsafe { &mut *Runtime::resident_ptr(target) };
    let fault = unsafe { &mut *Runtime::fault_ptr(target) };
    let life = unsafe { &mut *Runtime::lifecycle_ptr(target) };
    let waits = unsafe { &mut *Runtime::waits_ptr(target) };
    let objects = unsafe { &mut *Runtime::objects_ptr(target) };
    let control = unsafe { &mut *Runtime::memory_control_ptr(target) };
    let arena = unsafe { &mut *Runtime::endpoints_ptr(target) };
    let publications = unsafe { &mut *Runtime::publication_permits_ptr(target) };
    let invocations = unsafe { &mut *Runtime::invocations_ptr(target) };
    *fault = crate::production_runtime::ProductionFaultAuthority::armed_for_test();
    let mut transaction = boot.begin_production_generation_and_bind(ledger, resident,
        bytes, &presented, &policy, &mut CorrelatingBindExchange).unwrap();
    let mut gateway = FixtureBootResidentGateway::new();
    let mut clock = FixtureBootMonotonic { calls: 0, result: Ok(Deadline::new(1000, 9)) };
    let mut endpoints = EndpointAuthority::new(arena, waits);
    #[cfg(not(target_arch = "riscv64"))]
    let internal = internal_callback.is_some();
    #[cfg(target_arch = "riscv64")]
    let internal = false;
    #[cfg(not(target_arch = "riscv64"))]
    if let Some(callback) = internal_callback {
        let page_key = boot.workspace_exchange_page_key_for_test().unwrap();
        crate::boot_resident_gateway::with_test_resident_exchange(page_key, callback, || {
            boot.commit_production_residents_with_internal_semantic_sources(
                &mut transaction, resident, fault, life, &mut endpoints, publications,
                control, objects.devices_mut(), invocations,
                &mut DegradedBootEntropy, &mut clock, &mut gateway)
        }).unwrap().unwrap();
        let (semantic, transport) = boot.resident_correlation_counts_for_test().unwrap();
        assert!(semantic > 0);
        assert_eq!(transport, 0, "import-window records stay in the original finite transport fixture");
    }
    if !internal {
    boot.commit_production_residents_with_sources(&mut transaction, resident, fault, life,
        &mut endpoints, publications, control, objects.devices_mut(), invocations,
        &mut DegradedBootEntropy, &mut clock, &mut gateway).unwrap();
    }
    drop(transaction);
    freeze_production_inventory(ledger, &mut CorrelatingFreezeExchange).unwrap();
    let pm = boot.initial_handle_object(0, 0).unwrap();
    boot.start_production_pm(ledger, life, &mut endpoints, publications, control,
        objects.devices_mut(), fault, resident, Deadline::new(1001, 9)).unwrap();
    publish_production_boot_root_ready(ledger, life, endpoints.wait_core_mut(), pm,
        blueprint.root(0).unwrap().ready_contract_digest).unwrap();
    let pm_start = life.start_fact(pm).unwrap();
    let mut starts = [pm_start; 9];
    let mm_permit = life.process_handle_table(pm).unwrap().resolve(
        shared::system_boot::m1_pm_child_start_permit(1, 9).unwrap(),
        shared::kernel_abi::HandleType::StartPermit, Rights::NONE).unwrap().object;
    starts[1] = *boot.start_production_mm(ledger, life, &mut endpoints, publications, control,
        objects.devices_mut(), fault, resident, mm_permit, Deadline::new(1001, 9),
        &mut new_boot_start_scratch::<PRODUCTION_PUBLICATION_PERMITS>()).unwrap().value();
    let mut output = MaybeUninit::uninit();
    assert_eq!(boot.commit_production_mm_ready_with_gateway_outcome(ledger, life, resident,
        control, endpoints.wait_core_mut(), &mut gateway, starts[1].process,
        blueprint.root(1).unwrap().ready_contract_digest, &mut output).unwrap(),
        BootMaterializerCommitOutcome::Committed);
    let mut device_owner = DeviceGenerationOwnerSlot::vacant();
    device_owner.arm(ledger.generation().unwrap(), ledger.issue_device_gateway_operations().unwrap(),
        DeviceGatewaySession::new(M1DeviceFixture {
            inner: FixtureBootDeviceGateway::new().0,
            profiles: [3, 4].map(|index| manifest.m1_boot_topology().unwrap().system().roots()
                .root(index).unwrap().initial_handles.iter().find_map(|h| match h.publication {
                    MachineHandlePublicationProfile::Device(p) => Some(p), _ => None,
                }).unwrap()), selected: 0,
        }),
        SharedDmaControlPage(Rc::new(RefCell::new([0; DMA_CONTROL_PAGE_BYTES])))).unwrap();
    for index in 2..9 {
        let permit = life.process_handle_table(pm).unwrap().resolve(
            shared::system_boot::m1_pm_child_start_permit(index as u32, 9).unwrap(),
            shared::kernel_abi::HandleType::StartPermit, Rights::NONE).unwrap().object;
        starts[index] = *boot.start_production_post_mm_root(ledger, life, &mut endpoints,
            publications, invocations, objects.devices_mut(), fault, resident, &mut device_owner,
            pm, permit, Deadline::new(1001, 9),
            &mut new_boot_start_scratch::<PRODUCTION_PUBLICATION_PERMITS>()).unwrap().value();
        if index != 8 || assembler_ready {
            publish_production_boot_root_ready(ledger, life, endpoints.wait_core_mut(), starts[index].process,
                blueprint.root(index).unwrap().ready_contract_digest).unwrap();
        }
    }
    assert_eq!(ledger.health().unwrap().ready_mask, if assembler_ready { 0x1ff } else { 0xff });
    assert_eq!(control.phase(), MemoryControlPhase::Active);
    let assembler_table = life.process_handle_table(starts[8].process).unwrap();
    assert_eq!(assembler_table.occupied(), shared::system_boot::M1_SYSTEM_ASSEMBLER_INITIAL_HANDLE_COUNT);
    let namespace_provider = RawHandle::new(
        shared::system_boot::ASSEMBLER_NAMESPACE_PROVIDER_SLOT,
        shared::system_boot::BOOT_INITIAL_HANDLE_GENERATION,
        shared::kernel_abi::HandleType::Endpoint,
    ).unwrap();
    let namespace_capability = assembler_table.resolve(namespace_provider,
        shared::kernel_abi::HandleType::Endpoint,
        security::Rights::from_bits(crate::endpoint::ENDPOINT_RECEIVE.bits()
            | crate::endpoint::ENDPOINT_WAIT_RECEIVE.bits())).unwrap();
    assert_eq!(namespace_capability.grant.bounds.rights,
        security::Rights::from_bits(crate::endpoint::ENDPOINT_RECEIVE.bits()
            | crate::endpoint::ENDPOINT_WAIT_RECEIVE.bits()));
    assert_eq!(namespace_capability.grant.bounds.operation_budget_ceiling, 1);
    assert_eq!(namespace_capability.grant.bounds.delegation_depth, 0);
    let namespace_route = EndpointAuthority::new(arena, waits).route(namespace_capability.object).unwrap();
    assert_eq!(namespace_route.provider, starts[8].process);
    assert_eq!(namespace_route.publication.interface_id, shared::namespace::INTERFACE_ID);
    assert_eq!(namespace_route.publication.interface_revision, shared::namespace::INTERFACE_REVISION);
    assert_eq!(namespace_route.publication.operation_set_id, shared::namespace::OPERATION_SET_ID);
    starts
}
