//! MM's complete ordinary input check, borrowing the single received immutable input.
//!
//! Independent machine provisioning is an explicit argument. Neither forwarded observations
//! nor assembler projections establish an expectation here. These checks perform no publication,
//! layout, mapping or launch effects. Fallible reservations report capacity; allocations inside
//! the original complete checker retain its allocator's fatal OOM semantics.

use alloc::vec::Vec;
use package_native_core::dependency_bindings::PackageInput;
use shared::{
    boot_native_source::BootNativeSourceSelection,
    native_action::NativeTargetReference,
    native_assembly::NativeAssemblyRecord,
    package_record::PackageRecord,
    sealed_object::{ContentBinding, Observation},
    startup_abi::PackageBootProvisioning,
};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Input,
    Capacity,
    Checker(crate::assembler_catalog::Error),
    Kernel(runtime_native::trap::KernelCallError),
}

/// A checked ordinary object. Only the independently rebuilt code prefix can become mappings.
/// The remaining objects establish publication coverage by ordinary byte reads.
#[derive(Debug)]
pub struct CheckedSource<'a> {
    binding: ContentBinding,
    bytes: &'a [u8],
}

impl<'a> CheckedSource<'a> {
    pub fn binding(&self) -> ContentBinding {
        self.binding
    }

    pub fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Compare an intrinsic observation obtained from the actual retained Source. A forwarded
    /// Package observation is never a substitute for this read or for retained custody.
    pub fn check_observation(&self, bytes: &[u8]) -> Result<Observation, Error> {
        let observed = Observation::decode(bytes).map_err(|_| Error::Input)?;
        if observed.content != self.binding {
            return Err(Error::Input);
        }
        Ok(observed)
    }

    /// Read the actual held Source, comparing its complete intrinsic metadata and every byte.
    /// This allocates no second object and does not install a mapping or change custody.
    ///
    /// # Safety
    /// `source` must be this operation's live receiver-local Source. Its custody and the original
    /// deadline must survive all synchronous reads. Errors/unknowns belong to the original
    /// operation's cleanup; this function neither closes nor retries an unknown Source.
    #[cfg(target_os = "scriptos")]
    pub unsafe fn check_held(
        &self,
        source: shared::kernel_abi::RawHandle,
        deadline: shared::kernel_abi::AbsoluteDeadline,
    ) -> Result<Observation, Error> {
        unsafe {
            self.check_held_with(source, deadline, &mut |call| {
                runtime_native::trap::invoke(call)
            })
        }
    }

    pub(crate) unsafe fn check_held_with(
        &self,
        source: shared::kernel_abi::RawHandle,
        deadline: shared::kernel_abi::AbsoluteDeadline,
        execute: &mut impl FnMut(
            runtime_native::trap::TrapCall,
        ) -> Result<
            runtime_native::trap::KernelCallSuccess,
            runtime_native::trap::KernelCallError,
        >,
    ) -> Result<Observation, Error> {
        use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
        let kernel = |status| Error::Kernel(KernelCallError::Kernel(status));
        let mut observation = [0; shared::sealed_object::OBSERVATION_BYTES];
        let call =
            TrapCall::read_source_observation(source, observation.as_mut_ptr() as u64, deadline)
                .map_err(kernel)?;
        execute(call)
            .and_then(KernelCallSuccess::expect_source_observation)
            .map_err(Error::Kernel)?;
        let observed = self.check_observation(&observation)?;
        let mut output =
            zeroize::Zeroizing::new([0; shared::sealed_object::SOURCE_CONTENT_READ_MAX_BYTES]);
        let mut offset = 0;
        while offset < self.bytes.len() {
            let length = core::cmp::min(
                output.len(),
                core::cmp::min(4096 - offset % 4096, self.bytes.len() - offset),
            );
            let call = TrapCall::read_source_content(
                source,
                output.as_mut_ptr() as u64,
                offset as u64,
                length,
                deadline,
            )
            .map_err(kernel)?;
            execute(call)
                .and_then(|result| result.expect_source_content(length))
                .map_err(Error::Kernel)?;
            if output[..length] != self.bytes[offset..offset + length] {
                return Err(Error::Input);
            }
            output.fill(0);
            offset += length;
        }
        Ok(observed)
    }
}

/// Placement facts from the same checked client edge; these values grant no authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CheckedBulkProvider {
    Imported { source_slot: u32, provider_root_index: Option<u32> },
    Ordinary { source: shared::caller_source::CallerSource, provider_slot: u32 },
    /// Placement hint only. Kernel rejoins the actual initial client Endpoint and live provider.
    Local { entry: shared::startup_abi::EntryContractId },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CheckedBulkWindow {
    pub policy: shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile,
    pub provider: CheckedBulkProvider,
}

/// Same-pass output of MM's independently run checker. Byte borrows retain the single input
/// buffer lifetime; this object contains no assembler-derived expectation or runtime authority.
#[derive(Debug)]
pub struct CheckedInputs<'a> {
    projection: Vec<u8>,
    memory_limits: shared::resource_policy::MemoryPageLimits,
    sources: Vec<CheckedSource<'a>>,
    code_count: usize,
    instance: u16,
    startup_contract: Option<shared::startup_abi::EntryContractId>,
    environment_keys: Vec<alloc::string::String>,
    environment_maximum:u32,
    service_configuration: Vec<u8>,
    bulk_windows: [Option<CheckedBulkWindow>; shared::boot_policy::MAX_ORDINARY_BULK_WINDOW_PROFILES],
    memory_profile: Option<shared::boot_policy::MachineOrdinaryMemoryPolicyProfile>,
}

impl<'a> CheckedInputs<'a> {
    pub(crate) const fn memory_limits(&self) -> shared::resource_policy::MemoryPageLimits {
        self.memory_limits
    }
    pub(crate) fn into_projection(self) -> Vec<u8> {
        self.projection
    }

    pub fn projection(&self) -> &[u8] {
        &self.projection
    }
    pub(crate) const fn bulk_windows(&self) -> [Option<CheckedBulkWindow>; shared::boot_policy::MAX_ORDINARY_BULK_WINDOW_PROFILES] { self.bulk_windows }
    pub(crate) const fn memory_profile(&self) -> Option<shared::boot_policy::MachineOrdinaryMemoryPolicyProfile> { self.memory_profile }
    pub fn instance(&self) -> u16 {
        self.instance
    }
    /// Check launch data against the actual independently checked environment selection.
    pub fn check_startup_data<'b>(
        &self,
        bytes: &'b [u8],
    ) -> Result<shared::startup_abi::StartupDataView<'b>, Error> {
        let expected = self.startup_contract.ok_or(Error::Input)?;
        let view = shared::startup_abi::StartupDataView::parse(bytes).map_err(|_| Error::Input)?;
        let header = view.header();
        if header.entry_contract != expected
            || match header.environment {shared::startup_abi::StartupEnvironment::NoEnvironment=>self.environment_maximum!=0,shared::startup_abi::StartupEnvironment::EnvBlock{bytes,..}=>self.environment_maximum==0||bytes>self.environment_maximum}
            || header.action_display_bytes != 0
        {
            return Err(Error::Input);
        }
        if self.service_configuration.is_empty() {
            view.require_absent_provisioning().map_err(|_| Error::Input)?;
        } else if view.service_provisioning().map_err(|_| Error::Input)? != self.service_configuration {
            return Err(Error::Input);
        }
        Ok(view)
    }
    pub(crate) fn check_environment(&self,view:shared::environment_service::View,bytes:&[u8])->Result<(),Error>{
        let map=shared::environment_service::check_block(view,bytes).map_err(|_|Error::Input)?;
        if self.environment_maximum==0||bytes.len()>self.environment_maximum as usize||map.entries().any(|e|!self.environment_keys.iter().any(|k|k==e.key)){return Err(Error::Input);}Ok(())
    }
    pub fn code_sources(&self) -> &[CheckedSource<'a>] {
        &self.sources[..self.code_count]
    }
    pub fn publication_sources(&self) -> &[CheckedSource<'a>] {
        &self.sources[self.code_count..]
    }
}

/// Reconstruct the original full catalog and selected Native composition against MM's own
/// provisioning and exact target. `framed_packages` follows catalog forest order and encodes
/// three u64 LE lengths (record, complete object bytes, provenance), followed by those bytes.
/// Object boundaries come exclusively from each original PackageRecord's checked manifest.
///
/// This includes every catalog Action, current provenance, Namespace/State/External, complete
/// local selection, target/Entry/resources, ELF recipes and canonical publication coverage.
/// Actual Source custody/reads remain required before creating an AddressSpace. Stored raw
/// index pages are not re-observed here; their current-winner fact belongs to the original
/// Package AcquireSource path and must be matched by actual Source observations/bytes.
pub fn check<'a>(
    approved: PackageBootProvisioning<'_>,
    selection: BootNativeSourceSelection,
    target: NativeTargetReference<'_>,
    catalog_bytes: &[u8],
    record_bytes: &[u8],
    source_bytes: &[u8],
    framed_packages: &'a [u8],
) -> Result<CheckedInputs<'a>, Error> {
    with_checked_plan(
        approved, selection, target, catalog_bytes, record_bytes, source_bytes, framed_packages,
        |_, checked| Ok(checked),
    )
}

/// Consume the full independently checked plan before its graph/deployment borrows expire.
/// Input objects still borrow the one received package buffer; neither a plan nor placement
/// can escape through `R`. The projection remains metadata, never a reconstructed load plan.
/// This grants no Source custody, backing, mapping, seal or launch authority.
pub fn with_checked_plan<'a, R>(
    approved: PackageBootProvisioning<'_>,
    selection: BootNativeSourceSelection,
    target: NativeTargetReference<'_>,
    catalog_bytes: &[u8],
    record_bytes: &[u8],
    source_bytes: &[u8],
    framed_packages: &'a [u8],
    consume: impl FnOnce(
        &package_native_core::native_load_plan::NativeLoadPlan<'_>,
        CheckedInputs<'a>,
    ) -> Result<R, Error>,
) -> Result<R, Error> {
    with_checked_plan_for_scope(approved,selection,target,catalog_bytes,record_bytes,source_bytes,framed_packages,None,consume)
}

/// Same original checker with the actual pending Reply's caller-local User LA observation.
pub fn with_checked_plan_for_scope<'a, R>(
    approved: PackageBootProvisioning<'_>,
    selection: BootNativeSourceSelection,
    target: NativeTargetReference<'_>,
    catalog_bytes: &[u8],
    record_bytes: &[u8],
    source_bytes: &[u8],
    framed_packages: &'a [u8],
    scope: Option<shared::caller_user_scope::UserScope>,
    consume: impl FnOnce(
        &package_native_core::native_load_plan::NativeLoadPlan<'_>,
        CheckedInputs<'a>,
    ) -> Result<R, Error>,
) -> Result<R, Error> {
    let binding = approved.binding();
    let catalog = binding
        .check_catalog(binding.store_id(), catalog_bytes)
        .map_err(|_| Error::Input)?;
    let assembly = NativeAssemblyRecord::parse(record_bytes).map_err(|_| Error::Input)?;
    assembly
        .check_target_reference(target)
        .map_err(|_| Error::Input)?;
    let packages = parse_packages(framed_packages, catalog.forest(), assembly)?;
    let inputs: Vec<_> = packages
        .iter()
        .map(|p| PackageInput {
            manifest: p.record.manifest_bytes(),
            objects: &p.objects,
            provenance: p.provenance,
        })
        .collect();
    let keys = approved.trusted_keys().map_err(|_| Error::Input)?;
    let keys = &keys[..approved.key_count()];
    crate::assembler_catalog::check_complete_catalog(
        &catalog,
        &inputs,
        approved.trust_policy_epoch(),
        keys,
    )
    .map_err(Error::Checker)?;
    let (_, _, consumed) = crate::assembler_catalog::check_target_source_for_scope_with(
        selection,
        target,
        binding.store_id(),
        source_bytes,
        record_bytes,
        catalog.forest(),
        &inputs,
        approved.trust_policy_epoch(),
        keys,
        false,
        scope,
        |plan, launch, _| Ok((|| {
            let service_configuration = launch.service_configuration(assembly.source_object_id())
                .map_err(Error::Checker)?;
            let mut bulk_windows = [None; shared::boot_policy::MAX_ORDINARY_BULK_WINDOW_PROFILES];
            for (index, policy) in selection.ordinary_bulk_windows()
                .filter(|policy| policy.instance == launch.instance).enumerate()
            {
                if policy.source_object_id != assembly.source_object_id() || index >= bulk_windows.len() {
                    return Err(Error::Input);
                }
                let imported = launch.named_grants.iter().find(|(slot, _)| *slot == policy.endpoint_client_slot);
                let ordinary = launch.service_clients.iter().find(|client| client.target_slot == policy.endpoint_client_slot);
                let provider = match (imported, ordinary) {
                    (Some((_, row)), None) if row.kind == shared::kernel_abi::HandleType::Endpoint =>
                    CheckedBulkProvider::Imported {
                        source_slot: row.source_slot,
                        provider_root_index: row.provider_root_index,
                    },
                    (None, Some(client)) => CheckedBulkProvider::Ordinary {
                        source: shared::caller_source::CallerSource::new(assembly.source_object_id(), client.provider_instance)
                            .ok_or(Error::Input)?,
                        provider_slot: client.provider_slot,
                    },
                    _ => return Err(Error::Input),
                };
                bulk_windows[index] = Some(CheckedBulkWindow { policy, provider });
            }
            if let Some(scope) = scope {
                // Each checked User Entry owns its exact one/two-page zero-fill RW window.
                // No machine symbol/absolute VA becomes authority: the final seal and actual
                // Endpoint slots independently bind its ordinary private pages.
                let endpoints:&[u32]=match launch.startup_contract {
                    Some(entry) if entry==shared::shell_entry::ENTRY_ID=>&[6,7],
                    Some(entry) if entry==shared::file_actions::ENTRY_ID=>&[6],
                    Some(entry) if entry==shared::environment_actions::ENTRY_ID=>&[7],
                    _=>return Err(Error::Input),
                };
                let pages=endpoints.len()as u64;
                let mut segment = None;
                for (member, image) in plan.members().iter().enumerate() {
                    for candidate in image.recipe().segments() {
                        if candidate.flags == 6 && candidate.file_bytes == 0 && candidate.memory_bytes == pages*4096
                            && candidate.address % 4096 == 0 {
                            if segment.replace((member,candidate.address)).is_some() { return Err(Error::Input); }
                        }
                    }
                }
                let (member,offset)=segment.ok_or(Error::Input)?;
                for (index,&endpoint) in endpoints.iter().enumerate() {
                    let policy=shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile{
                        source_object_id:assembly.source_object_id(),instance:launch.instance,
                        profile_key:shared::kernel_abi::BulkBufferProfileKey::new(u64::from(endpoint-5)).ok_or(Error::Input)?,
                        backing:shared::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage{
                            member:u16::try_from(member).map_err(|_|Error::Input)?,offset:offset+index as u64*4096},
                        page_count:1,endpoint_client_slot:endpoint,
                        mode:shared::boot_policy::MachineBulkBufferMode::WriteTransferred,
                        security_class:shared::memory_security::MemorySecurityClass::Ordinary,
                        operation_budget:1,deadline_window_ticks:scope.expires,
                    };
                    bulk_windows[index]=Some(CheckedBulkWindow{policy,provider:CheckedBulkProvider::Local{
                        entry:if endpoint==6 {shared::vfs_service::ENTRY_ID}else{shared::environment_service::ENTRY_ID}}});
                }
            }
            let mut memory_profile = None;
            for profile in selection.ordinary_memory_profiles().filter(|profile| profile.instance == launch.instance) {
                if profile.source_object_id != assembly.source_object_id() || memory_profile.replace(profile).is_some() {
                    return Err(Error::Input);
                }
            }
            let code_count = plan.members().len();
            if code_count > launch.sources.len() {
                return Err(Error::Input);
            }
            let mut sources = Vec::new();
            sources
                .try_reserve_exact(launch.sources.len())
                .map_err(|_| Error::Capacity)?;
            for binding in launch.sources {
                let package = packages
                    .iter()
                    .find(|p| p.record.manifest().revision_digest() == binding.publication.revision)
                    .ok_or(Error::Input)?;
                let index = usize::try_from(binding.object_index).map_err(|_| Error::Input)?;
                let object = package
                    .record
                    .manifest()
                    .object(index)
                    .ok_or(Error::Input)?;
                let bytes = *package.objects.get(index).ok_or(Error::Input)?;
                if object.kind != binding.kind
                    || object.hash != binding.object_hash
                    || object.byte_length != binding.byte_length
                    || bytes.len() as u64 != binding.byte_length
                    || shared::raw_store::raw_store_object_id(package.record.as_bytes())
                        != binding.publication.winner_record_id
                {
                    return Err(Error::Input);
                }
                sources.push(CheckedSource { binding, bytes });
            }
            consume(plan, CheckedInputs {
                projection: launch.projection,
                memory_limits: launch.limits.memory_page_limits(),
                sources,
                code_count,
                instance: launch.instance,
                startup_contract: launch.startup_contract,
                environment_keys:launch.environment_keys,
                environment_maximum:launch.environment_maximum,
                service_configuration,
                bulk_windows,
                memory_profile,
            })
        })()),
    )
    .map_err(Error::Checker)?;
    consumed
}

struct FramedPackage<'a> {
    record: PackageRecord<'a>,
    objects: Vec<&'a [u8]>,
    provenance: &'a [u8],
}

fn parse_packages<'a>(
    bytes: &'a [u8],
    forest: &shared::dependency_forest::DependencyForest<'_>,
    assembly: NativeAssemblyRecord<'_>,
) -> Result<Vec<FramedPackage<'a>>, Error> {
    let mut reader = Reader(bytes);
    let mut packages = Vec::new();
    packages
        .try_reserve_exact(forest.node_count())
        .map_err(|_| Error::Capacity)?;
    for node in 0..forest.node_count() {
        let record_length = reader.length()?;
        let objects_length = reader.length()?;
        let provenance_length = reader.length()?;
        check_package_lengths(objects_length, provenance_length)?;
        let record = PackageRecord::parse(reader.take(record_length)?).map_err(|_| Error::Input)?;
        let revision = forest.node(node).ok_or(Error::Input)?.revision();
        if record.manifest().revision_digest() != revision {
            return Err(Error::Input);
        }
        // The Assembly publishes the selected source forest, which may be a subset of the
        // full catalog. All catalog packages still pass the complete current checker below.
        if (0..assembly.publication_count())
            .filter_map(|i| assembly.publication(i))
            .any(|row| {
                row.revision == revision
                    && row.winner_record_id
                        != shared::raw_store::raw_store_object_id(record.as_bytes())
            })
        {
            return Err(Error::Input);
        }
        let mut object_reader = Reader(reader.take(objects_length)?);
        let mut objects = Vec::new();
        objects
            .try_reserve_exact(record.manifest().counts()[0])
            .map_err(|_| Error::Capacity)?;
        for index in 0..record.manifest().counts()[0] {
            let object = record.manifest().object(index).ok_or(Error::Input)?;
            let length = usize::try_from(object.byte_length).map_err(|_| Error::Input)?;
            objects.push(object_reader.take(length)?);
        }
        if !object_reader.0.is_empty() {
            return Err(Error::Input);
        }
        let provenance = reader.take(provenance_length)?;
        let expected_length = u64::from(record.attestation_count())
            .checked_mul(shared::build_provenance::BUILD_PROVENANCE_BYTES as u64)
            .ok_or(Error::Input)?;
        let root = record.provenance_mapping();
        if provenance.len() as u64 != expected_length
            || root.byte_length() != expected_length
            || shared::package_manifest::object_hash(provenance) != root.object_hash()
        {
            return Err(Error::Input);
        }
        packages.push(FramedPackage {
            record,
            objects,
            provenance,
        });
    }
    if !reader.0.is_empty() {
        return Err(Error::Input);
    }
    Ok(packages)
}

// Preserve the original Package full-input query profile. This is a format/provider bound,
// not an MM heap admission or a promise that the allocating checker can recover from OOM.
fn check_package_lengths(objects: usize, provenance: usize) -> Result<(), Error> {
    let total = u64::try_from(objects.checked_add(provenance).ok_or(Error::Capacity)?)
        .map_err(|_| Error::Capacity)?;
    let provenance = u64::try_from(provenance).map_err(|_| Error::Capacity)?;
    if total > shared::system_boot::PACKAGE_CONTENT_QUERY_MAX_CLOSURE_BYTES
        || provenance > shared::system_boot::PACKAGE_CONTENT_QUERY_MAX_PROVENANCE_BYTES
    {
        return Err(Error::Capacity);
    }
    Ok(())
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], Error> {
        let (bytes, rest) = self.0.split_at_checked(length).ok_or(Error::Input)?;
        self.0 = rest;
        Ok(bytes)
    }
    fn length(&mut self) -> Result<usize, Error> {
        usize::try_from(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
            .map_err(|_| Error::Input)
    }
}

/// Compute the canonical Package input length directly from the original retained records,
/// objects and provenance. No second immutable archive or manifest copy is created.
pub fn package_input_length(
    assembly: &crate::assembler_catalog::CollectedAssembly,
) -> Result<usize, Error> {
    visit_package_segments(assembly, &mut |_| Ok(()))
}

/// Fill one transport window from the same retained immutable input. The full length/shape is
/// checked before changing `output`; chunks may split any header, record or object boundary.
/// `offset == total` returns zero. The original operation owns ordering and exact replay.
pub fn copy_package_input_range(
    assembly: &crate::assembler_catalog::CollectedAssembly,
    offset: usize,
    output: &mut [u8],
) -> Result<usize, Error> {
    let total = package_input_length(assembly)?;
    if offset > total {
        return Err(Error::Input);
    }
    let copied = core::cmp::min(output.len(), total - offset);
    let mut position = 0usize;
    let mut written = 0;
    visit_package_segments(assembly, &mut |segment| {
        let end = position.checked_add(segment.len()).ok_or(Error::Input)?;
        if written < copied && end > offset {
            let start = offset.saturating_sub(position);
            let length = core::cmp::min(segment.len() - start, copied - written);
            output[written..written + length].copy_from_slice(&segment[start..start + length]);
            written += length;
        }
        position = end;
        Ok(())
    })?;
    Ok(written)
}

fn visit_package_segments(
    assembly: &crate::assembler_catalog::CollectedAssembly,
    visit: &mut impl FnMut(&[u8]) -> Result<(), Error>,
) -> Result<usize, Error> {
    let mut total = 0usize;
    for package in assembly.packages() {
        let record = PackageRecord::parse(package.record()).map_err(|_| Error::Input)?;
        if record.manifest().counts()[0] != package.objects().len()
            || record.provenance_mapping().byte_length() != package.provenance().len() as u64
        {
            return Err(Error::Input);
        }
        let mut objects_length = 0usize;
        for (index, object) in package.objects().iter().enumerate() {
            if object.len() as u64
                != record
                    .manifest()
                    .object(index)
                    .ok_or(Error::Input)?
                    .byte_length
            {
                return Err(Error::Input);
            }
            objects_length = objects_length
                .checked_add(object.len())
                .ok_or(Error::Input)?;
        }
        check_package_lengths(objects_length, package.provenance().len())?;
        let mut lengths = [0; 24];
        for (slot, length) in lengths.chunks_exact_mut(8).zip([
            package.record().len(),
            objects_length,
            package.provenance().len(),
        ]) {
            let length = u64::try_from(length).map_err(|_| Error::Input)?;
            slot.copy_from_slice(&length.to_le_bytes());
        }
        let mut segment = |bytes: &[u8]| -> Result<(), Error> {
            total = total.checked_add(bytes.len()).ok_or(Error::Input)?;
            visit(bytes)
        };
        segment(&lengths)?;
        segment(package.record())?;
        for object in package.objects() {
            segment(object)?;
        }
        segment(package.provenance())?;
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{vec, vec::Vec};
    use runtime_native::trap::{KernelCallError, KernelCallSuccess};
    use shared::bootstrap_catalog::{Catalog, CatalogBinding};
    use shared::kernel_abi::{
        decode_request, AbsoluteDeadline, DecodedKernelRequest, HandleType, KernelStatus, RawHandle,
    };

    fn fixture() -> crate::assembler_catalog::CollectedAssembly {
        crate::assembler_catalog::tests::native_graph_candidate_with_sequence(None, false, 19)
            .unwrap()
            .unwrap()
    }

    // Host-only test machine approval, fixed before each adversarial request. Runtime takes
    // PackageBootProvisioning from MM's own checked StartupData, never derives it here.
    fn startup(binding: CatalogBinding, epoch: u64, wrong_key: bool) -> Vec<u8> {
        let key = shared::build_provenance::TrustedProvenanceKey::from_public_key(if wrong_key {
            [41; 32]
        } else {
            *include_bytes!("../../packaging/tests/fixtures/native-provenance/builder.pub")
        })
        .unwrap();
        let mut trust = [0; 80];
        trust[..8].copy_from_slice(&epoch.to_le_bytes());
        trust[8..12].copy_from_slice(&1u32.to_le_bytes());
        trust[16..48].copy_from_slice(&key.key_id());
        trust[48..].copy_from_slice(&key.public_key());
        packaging::boot_root::encode_assembler_boot_provisioning_with_source(
            shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID,
            binding,
            None,
            None,
            &[],
            &trust,
        )
        .unwrap()
    }
    fn approval(startup: &[u8]) -> PackageBootProvisioning<'_> {
        shared::startup_abi::StartupDataView::parse(startup)
            .unwrap()
            .assembler_boot_provisioning()
            .unwrap()
            .package_inputs()
    }
    fn binding(assembly: &crate::assembler_catalog::CollectedAssembly) -> CatalogBinding {
        CatalogBinding::for_catalog([0x91; 32], &Catalog::parse(assembly.catalog()).unwrap())
            .unwrap()
    }
    fn serialized(assembly: &crate::assembler_catalog::CollectedAssembly) -> Vec<u8> {
        let mut output = vec![0; package_input_length(assembly).unwrap()];
        let length = copy_package_input_range(assembly, 0, &mut output).unwrap();
        assert_eq!(length, output.len());
        output
    }
    fn target<'a>(
        assembly: &crate::assembler_catalog::CollectedAssembly,
        selection: &'a BootNativeSourceSelection,
    ) -> NativeTargetReference<'a> {
        NativeTargetReference {
            assembly_object_id: shared::raw_store::raw_store_object_id(assembly.record()),
            action: selection.action(),
        }
    }
    fn checked<'a>(
        assembly: &crate::assembler_catalog::CollectedAssembly,
        startup: &[u8],
        bytes: &'a [u8],
    ) -> Result<CheckedInputs<'a>, Error> {
        let selection = packaging::boot_native_source::qemu_system_source_fixture()
            .unwrap()
            .selection();
        check(
            approval(startup),
            selection,
            target(assembly, &selection),
            assembly.catalog(),
            assembly.record(),
            assembly.source(),
            bytes,
        )
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn synthetic_catalog_full_roster_joins_original_collector_and_mm_checker() {
        // Bind the retained consumer/provider catalog and source fixture independently from the
        // collector observations; retain the machine trust roster for provenance verification.
        let trusted_keys = &packaging::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS;
        let actual_source = packaging::boot_native_source::qemu_system_source_fixture().unwrap();
        let selection = actual_source.selection();
        // This end-to-end collector case exercises the retained consumer/provider fixture.
        let catalog = include_bytes!("../../packaging/tests/fixtures/bootstrap/m1-consumer-catalog.bin");
        let parsed_catalog = Catalog::parse(catalog).unwrap();
        let binding = shared::bootstrap_catalog::CatalogBinding::for_catalog(
            [0x69; 32],
            &parsed_catalog,
        )
        .unwrap();
        let view = Catalog::parse(catalog).unwrap();
        assert_eq!(view.action_count(), 2);
        assert_eq!(view.forest().node_count(), 2);
        assert_eq!(view.action(0).unwrap().name, "consumer");
        assert_eq!(view.action(1).unwrap().name, "consumer-alias");
        let mut trust = vec![0; 16 + trusted_keys.len() * 64];
        trust[..8].copy_from_slice(
            &packaging::qemu_virt_m1_c3::PROVENANCE_TRUST_POLICY_EPOCH.to_le_bytes(),
        );
        trust[8..12].copy_from_slice(&(trusted_keys.len() as u32).to_le_bytes());
        for (row, key) in trust[16..].chunks_exact_mut(64).zip(trusted_keys) {
            row[..32].copy_from_slice(&key.key_id());
            row[32..].copy_from_slice(&key.public_key());
        }
        let startup = packaging::boot_root::encode_mm_boot_provisioning_with_source(
            shared::system_boot::MM_ENTRY_CONTRACT_ID,
            binding,
            Some(selection),
            &trust,
        )
        .unwrap();
        let approved = shared::startup_abi::StartupDataView::parse(&startup)
            .unwrap()
            .mm_boot_provisioning()
            .unwrap();
        assert_eq!(approved.binding(), binding);
        assert_eq!(approved.source_selection(), Some(selection));
        let assembly = crate::assembler_catalog::tests::native_graph_candidate_with_approval(
            None,
            false,
            19,
            Some((
                catalog,
                binding,
                packaging::qemu_virt_m1_c3::PROVENANCE_TRUST_POLICY_EPOCH,
                trusted_keys,
                selection,
            )),
        )
        .unwrap()
        .unwrap();
        assert_eq!(actual_source.selection(), selection);
        assert_eq!(assembly.source(), actual_source.bytes());
        let bytes = serialized(&assembly);
        let rebuilt = check(
            approved.package_inputs(),
            selection,
            target(&assembly, &selection),
            catalog,
            assembly.record(),
            assembly.source(),
            &bytes,
        )
        .unwrap();
        assert_eq!(rebuilt.code_sources().len(), 2);
        assert!(rebuilt.publication_sources().is_empty());
        let code = [
            include_bytes!("../../packaging/tests/fixtures/native-content/consumer.elf").as_slice(),
            include_bytes!("../../packaging/tests/fixtures/native-content/provider1.elf")
                .as_slice(),
        ];
        for (received, original) in rebuilt.code_sources().iter().zip(code) {
            assert_eq!(received.bytes(), original);
        }
        // The collector's single run-only catalog cannot replace the independently approved
        // complete two-Action catalog, even though it describes this same valid launch.
        let run_only = fixture();
        assert!(matches!(
            check(
                approved.package_inputs(),
                selection,
                target(&assembly, &selection),
                run_only.catalog(),
                assembly.record(),
                assembly.source(),
                &bytes,
            ),
            Err(Error::Input)
        ));
    }

    #[test]
    fn complete_plan_callback_materializes_one_checked_placement_from_borrowed_inputs() {
        let assembly = fixture();
        let startup = startup(binding(&assembly), 1, false);
        let bytes = serialized(&assembly);
        let selection = packaging::boot_native_source::qemu_system_source_fixture()
            .unwrap()
            .selection();
        let mut callbacks = 0;
        let mut placements = 0;
        let mut materializations = 0;
        let entry = with_checked_plan(
            approval(&startup), selection, target(&assembly, &selection),
            assembly.catalog(), assembly.record(), assembly.source(), &bytes,
            |plan, checked| {
                callbacks += 1;
                assert_eq!(plan.members().len(), 2);
                assert_eq!(checked.code_sources().len(), 2);
                assert_eq!(plan.members()[0].providers(), &[1]);
                let input_start = bytes.as_ptr() as usize;
                let input_end = input_start + bytes.len();
                for source in checked.code_sources().iter().chain(checked.publication_sources()) {
                    let start = source.bytes().as_ptr() as usize;
                    assert!(start >= input_start && start + source.bytes().len() <= input_end);
                }
                let bases = [0x4000_0000, 0x5000_0000];
                placements += 1;
                let placement = plan.place(&bases).unwrap();
                for (index, member) in plan.members().iter().enumerate() {
                    let recipe = member.recipe();
                    let mut output = vec![0xa5; recipe.image_bytes() as usize];
                    let written = placement.materialize(index as u16, &mut output).unwrap();
                    materializations += 1;
                    assert_eq!(written, output.len());
                    // Check real segment/BSS bytes, not just a serialized projection.
                    let input = checked.code_sources()[index].bytes();
                    for segment in recipe.segments() {
                        for offset in 0..segment.memory_bytes {
                            let address = segment.address + offset;
                            if member.relocations().iter().any(|r| {
                                address >= r.offset && address < r.offset + 8
                            }) {
                                continue;
                            }
                            let expected = if offset < segment.file_bytes {
                                input[(segment.file_offset + offset) as usize]
                            } else { 0 };
                            assert_eq!(output[address as usize], expected);
                        }
                    }
                    for relocation in member.relocations() {
                        let offset = relocation.offset as usize;
                        assert_eq!(
                            u64::from_le_bytes(output[offset..offset + 8].try_into().unwrap()),
                            bases[usize::from(relocation.target_member)] + relocation.value,
                        );
                    }
                }
                assert!(!plan.members()[0].relocations().is_empty());
                Ok(bases[0] + plan.members()[0].recipe().entry().unwrap())
            },
        ).unwrap();
        assert!(entry >= 0x4000_0000);
        assert_eq!((callbacks, placements, materializations), (1, 1, 2));
    }

    #[test]
    fn invalid_target_or_selection_never_enters_plan_callback_or_touches_output() {
        let assembly = fixture();
        let startup = startup(binding(&assembly), 1, false);
        let bytes = serialized(&assembly);
        let selection = packaging::boot_native_source::qemu_system_source_fixture()
            .unwrap()
            .selection();
        let mut limits = selection.limits();
        limits.resident_pages -= 1;
        let changed_selection = BootNativeSourceSelection::new(
            selection.owner_policy(), selection.workspace_generation(), selection.domain(),
            selection.source_bytes(), selection.action(), selection.entry_contract(), limits,
            selection.complete_selection_id(),
        ).unwrap();
        for change_selection in [false, true] {
            let mut selected_target = target(&assembly, &selection);
            let selected = if change_selection {
                changed_selection
            } else {
                selected_target.assembly_object_id[0] ^= 1;
                selection
            };
            let mut callbacks = 0;
            let mut output = [0xa5; 64];
            let result = with_checked_plan(
                approval(&startup), selected, selected_target, assembly.catalog(),
                assembly.record(), assembly.source(), &bytes,
                |_, _| { callbacks += 1; output.fill(0); Ok(()) },
            );
            assert!(result.is_err());
            assert_eq!(callbacks, 0);
            assert_eq!(output, [0xa5; 64]);
        }
    }

    #[test]
    fn full_catalog_rebuild_borrows_one_framed_input_and_streams_across_every_boundary() {
        let assembly = fixture();
        let startup = startup(binding(&assembly), 1, false);
        let bytes = serialized(&assembly);
        let rebuilt = checked(&assembly, &startup, &bytes).unwrap();
        assert_eq!(rebuilt.instance(), assembly.launch().unwrap().instance);
        assert_eq!(rebuilt.projection(), assembly.launch().unwrap().projection);
        assert_eq!(rebuilt.code_sources().len(), 2);
        assert!(rebuilt.publication_sources().is_empty());
        for source in rebuilt.code_sources() {
            let offset = source.bytes().as_ptr() as usize - bytes.as_ptr() as usize;
            assert_eq!(
                source.bytes(),
                &bytes[offset..offset + source.bytes().len()]
            );
            assert_eq!(
                source.binding().object_hash,
                shared::package_manifest::object_hash(source.bytes())
            );
        }
        for width in [1, 7, 23, 4096, 8192] {
            let mut actual = Vec::new();
            let mut window = vec![0xa5; width];
            while actual.len() < bytes.len() {
                let n = copy_package_input_range(&assembly, actual.len(), &mut window).unwrap();
                assert!(n > 0);
                actual.extend_from_slice(&window[..n]);
            }
            assert_eq!(actual, bytes);
        }
        let mut untouched = [0xa5; 9];
        assert_eq!(
            copy_package_input_range(&assembly, bytes.len(), &mut untouched),
            Ok(0)
        );
        assert_eq!(
            copy_package_input_range(&assembly, bytes.len() + 1, &mut untouched),
            Err(Error::Input)
        );
        assert_eq!(untouched, [0xa5; 9]);
    }

    #[test]
    fn complete_inputs_reject_missing_reordered_corrupt_and_overflowing_package_frames() {
        let assembly = fixture();
        let startup = startup(binding(&assembly), 1, false);
        let original = serialized(&assembly);
        let record_length = u64::from_le_bytes(original[..8].try_into().unwrap()) as usize;
        let objects_length = u64::from_le_bytes(original[8..16].try_into().unwrap()) as usize;
        let proof_length = u64::from_le_bytes(original[16..24].try_into().unwrap()) as usize;
        let first_end = 24 + record_length + objects_length + proof_length;
        for case in 0..12 {
            let mut bytes = original.clone();
            match case {
                0 => {
                    bytes.pop();
                }
                1 => bytes.push(0),
                2 => bytes[..8].copy_from_slice(&u64::MAX.to_le_bytes()),
                3 => bytes[8..16].copy_from_slice(&u64::MAX.to_le_bytes()),
                4 => bytes[16..24].copy_from_slice(&u64::MAX.to_le_bytes()),
                5 => bytes[24 + record_length] ^= 1,
                6 => bytes[first_end - 1] ^= 1,
                7 => {
                    bytes.rotate_left(first_end);
                }
                8 => {
                    bytes.truncate(first_end);
                }
                9 => bytes[24 + 12] ^= 1,
                10 => bytes[8..16].copy_from_slice(
                    &(shared::system_boot::PACKAGE_CONTENT_QUERY_MAX_CLOSURE_BYTES + 1)
                        .to_le_bytes(),
                ),
                11 => bytes[16..24].copy_from_slice(
                    &(shared::system_boot::PACKAGE_CONTENT_QUERY_MAX_PROVENANCE_BYTES + 1)
                        .to_le_bytes(),
                ),
                _ => unreachable!(),
            }
            assert!(
                checked(&assembly, &startup, &bytes).is_err(),
                "package drift {case}"
            );
        }
    }

    #[test]
    fn independent_catalog_trust_selection_and_exact_target_cannot_be_replaced_by_request() {
        let assembly = fixture();
        let original_startup = startup(binding(&assembly), 1, false);
        let packages = serialized(&assembly);
        for policy in [
            startup(binding(&assembly), 2, false),
            startup(binding(&assembly), 1, true),
        ] {
            assert!(checked(&assembly, &policy, &packages).is_err());
        }
        let approved = approval(&original_startup);
        let selection = packaging::boot_native_source::qemu_system_source_fixture()
            .unwrap()
            .selection();
        let original_target = target(&assembly, &selection);
        for case in 0..5 {
            let mut catalog = assembly.catalog().to_vec();
            let mut record = assembly.record().to_vec();
            let mut source = assembly.source().to_vec();
            let mut target = original_target;
            match case {
                0 => catalog[0] ^= 1,
                1 => *record.last_mut().unwrap() ^= 1,
                2 => source[0] ^= 1,
                3 => target.assembly_object_id[0] ^= 1,
                4 => target.action.name = "missing",
                _ => unreachable!(),
            }
            assert!(
                check(approved, selection, target, &catalog, &record, &source, &packages).is_err()
            );
        }
        let mut limits = selection.limits();
        limits.resident_pages -= 1;
        let unapproved_selection = BootNativeSourceSelection::new(
            selection.owner_policy(),
            selection.workspace_generation(),
            selection.domain(),
            selection.source_bytes(),
            selection.action(),
            selection.entry_contract(),
            limits,
            selection.complete_selection_id(),
        )
        .unwrap();
        assert!(check(
            approved,
            unapproved_selection,
            original_target,
            assembly.catalog(),
            assembly.record(),
            assembly.source(),
            &packages
        )
        .is_err());
    }

    #[test]
    fn actual_source_reads_require_full_metadata_exact_bytes_page_local_ranges_and_terminal_success(
    ) {
        let assembly = fixture();
        let startup = startup(binding(&assembly), 1, false);
        let bytes = serialized(&assembly);
        let rebuilt = checked(&assembly, &startup, &bytes).unwrap();
        let expected = &rebuilt.code_sources()[0];
        let source = RawHandle::new(11, 2, HandleType::Source).unwrap();
        let deadline = AbsoluteDeadline::new(300, 5);
        for case in 0..18 {
            let mut content = expected.binding();
            match case {
                1 => content.store_id[0] ^= 1,
                2 => content.publication.revision[0] ^= 1,
                3 => content.publication.winner_record_id[0] ^= 1,
                4 => content.publication.ref_sequence += 1,
                5 => content.trust_epoch += 1,
                6 => content.object_index += 1,
                7 => content.kind = shared::package_manifest::ObjectKind::Content,
                8 => content.object_hash[0] ^= 1,
                9 => content.byte_length += 1,
                10 => content.maximum_permissions = shared::sealed_object::PERMISSION_READ,
                _ => {}
            }
            let mut encoded = [0; shared::sealed_object::OBSERVATION_BYTES];
            Observation {
                content,
                seal_generation: 17,
            }
            .encode(&mut encoded)
            .unwrap();
            if case == 11 {
                encoded[192..].fill(0);
            }
            let mut offsets = Vec::new();
            let result = unsafe {
                expected.check_held_with(source, deadline, &mut |call| {
                    let DecodedKernelRequest::CapInvoke(request) =
                        decode_request(call.call() as u64, call.words()).unwrap()
                    else {
                        panic!("Source intrinsic reads only");
                    };
                    assert_eq!(request.target, source);
                    assert_eq!(request.deadline, deadline);
                    if request.control.operation()
                        == shared::sealed_object::SOURCE_OPERATION_READ_OBSERVATION
                    {
                        core::slice::from_raw_parts_mut(
                            request.inline_words[0] as *mut u8,
                            encoded.len(),
                        )
                        .copy_from_slice(&encoded);
                        return if case == 12 {
                            Err(KernelCallError::UnknownKernelStatus(u64::MAX))
                        } else {
                            Ok(KernelCallSuccess {
                                words: [encoded.len() as u64, 0, 0],
                            })
                        };
                    }
                    assert_eq!(
                        request.control.operation(),
                        shared::sealed_object::SOURCE_OPERATION_READ_CONTENT
                    );
                    let (offset, length) =
                        shared::sealed_object::content_read_range(request.inline_words[1]);
                    assert!(length <= 480 && offset % 4096 + length as u64 <= 4096);
                    assert_eq!(
                        offset as usize,
                        offsets.iter().map(|&(_, n)| n).sum::<usize>()
                    );
                    offsets.push((offset, length));
                    let output =
                        core::slice::from_raw_parts_mut(request.inline_words[0] as *mut u8, length);
                    output.copy_from_slice(
                        &expected.bytes()[offset as usize..offset as usize + length],
                    );
                    match case {
                        13 => {
                            output[length - 1] ^= 1;
                            Ok(KernelCallSuccess {
                                words: [length as u64, 0, 0],
                            })
                        }
                        14 => Err(KernelCallError::Kernel(KernelStatus::InvalidUserBuffer)),
                        15 => Ok(KernelCallSuccess {
                            words: [length as u64 - 1, 0, 0],
                        }),
                        16 => Ok(KernelCallSuccess {
                            words: [length as u64, 0, 1],
                        }),
                        17 => {
                            if offset as usize + length == expected.bytes().len() {
                                output[length - 1] ^= 1;
                            }
                            Ok(KernelCallSuccess {
                                words: [length as u64, 0, 0],
                            })
                        }
                        _ => Ok(KernelCallSuccess {
                            words: [length as u64, 0, 0],
                        }),
                    }
                })
            };
            if case == 0 {
                assert_eq!(result.unwrap().seal_generation, 17);
                assert_eq!(
                    offsets.iter().map(|&(_, n)| n).sum::<usize>(),
                    expected.bytes().len()
                );
                assert!(offsets.len() > 1);
            } else {
                assert!(result.is_err(), "actual source drift/failure {case}");
                if case == 17 {
                    assert_eq!(
                        offsets.iter().map(|&(_, n)| n).sum::<usize>(),
                        expected.bytes().len()
                    );
                } else {
                    assert_eq!(offsets.len(), usize::from(case >= 13));
                }
            }
        }
    }
}
