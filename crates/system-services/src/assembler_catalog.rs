//! Assembler-owned Package catalog client. The eventual assembler Entry supplies the live
//! ProcessSelf, Clock, Package Endpoint and 64 KiB Ordinary owner window; this module does
//! not invent slots, Ready, CatalogBinding delivery or a 156KiB catalog cache.
//!
//! `expected` is the assembler's independent machine CatalogBinding. A successful body is rebound
//! to that input; the provider's bytes never become the expectation. Range copies go into a
//! caller-owned destination.

use crate::boot_invocation;
use runtime_native::trap::{
    ControlBufferSnapshot, InvocationStartResult, KernelCallError, KernelCallSuccess, TrapCall,
};
use shared::bootstrap_catalog::CatalogBinding;
use shared::kernel_abi::{
    AbsoluteDeadline, InvocationResultEnvelope, KernelStatus, RawHandle,
    PROCESS_CONTROL_BUFFER_MAX_BYTES,
};
use shared::package_catalog_service::{self as receipt, Observation};
use shared::startup_abi::PackageBootProvisioning;

const PAGE_BYTES: usize = 4096;
const WINDOW_BYTES: usize = receipt::WINDOW_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Kernel(KernelCallError),
    Protocol(receipt::Error),
    Provider(receipt::Status),
    Body,
    Capacity,
    Provenance(shared::build_provenance::BuildProvenanceError),
}

/// Acquire the complete object selected by the original checked target. Only length and the
/// permission ceiling are observable in this Reply; MM must compare the retained full binding
/// against the actual Source before creating the ordinary layout.
///
/// # Safety
/// Same live handles and exclusive owner-window contract as [`describe_catalog`]. On error the
/// caller must enter its original fatal cleanup; an unknown TakeResult/Close can still own Source.
#[cfg(target_os = "scriptos")]
pub unsafe fn acquire_source(
    expected: shared::sealed_object::ContentBinding,
    process_self: RawHandle,
    clock: RawHandle,
    package_endpoint: RawHandle,
    owner_page: *mut u8,
    request_ticks: u64,
    end: AbsoluteDeadline,
) -> Result<RawHandle, Error> {
    unsafe {
        acquire_source_with(
            expected,
            process_self,
            clock,
            package_endpoint,
            owner_page,
            request_ticks,
            end,
            &mut |call| runtime_native::trap::invoke(call),
        )
    }
}

/// This reads all bytes of the same held Source; it checks the producer's immutable content
/// identity without introducing another allocation, reference or launch authority.
///
/// # Safety
/// The original Source and deadline must remain live through the synchronous calls. Any error
/// belongs to the caller's original fatal cleanup, before retaining or publishing the result.
#[cfg(target_os = "scriptos")]
pub unsafe fn check_source_content(
    expected: shared::sealed_object::ContentBinding,
    source: RawHandle,
    deadline: AbsoluteDeadline,
) -> Result<(), Error> {
    unsafe {
        check_source_content_with(expected, source, deadline, &mut |call| {
            runtime_native::trap::invoke(call)
        })
    }
}

pub(crate) unsafe fn check_source_content_with(
    expected: shared::sealed_object::ContentBinding,
    source: RawHandle,
    deadline: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), Error> {
    expected.validate().map_err(|_| Error::Body)?;
    let mut hash = blake3::Hasher::new();
    hash.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
    hash.update(&expected.byte_length.to_le_bytes());
    let mut output =
        zeroize::Zeroizing::new([0; shared::sealed_object::SOURCE_CONTENT_READ_MAX_BYTES]);
    let mut offset = 0;
    while offset < expected.byte_length {
        let bytes = core::cmp::min(
            output.len() as u64,
            core::cmp::min(4096 - offset % 4096, expected.byte_length - offset),
        ) as usize;
        let call = TrapCall::read_source_content(
            source,
            output.as_mut_ptr() as u64,
            offset,
            bytes,
            deadline,
        )
        .map_err(|status| Error::Kernel(KernelCallError::Kernel(status)))?;
        execute(call)
            .and_then(|result| result.expect_source_content(bytes))
            .map_err(Error::Kernel)?;
        hash.update(&output[..bytes]);
        output.fill(0);
        offset += bytes as u64;
    }
    if hash.finalize().as_bytes() != &expected.object_hash {
        return Err(Error::Body);
    }
    Ok(())
}

/// Compare the actual held Source's intrinsic observation with this launch's checked binding.
/// This does not retain or release the Source. Any failure belongs to the caller's fatal cleanup.
///
/// # Safety
/// Source and deadline are from the original live launch. No concurrent access may alias the
/// synchronous output. Unknown or partial copy results must not be parsed or retried.
#[cfg(target_os = "scriptos")]
pub unsafe fn check_source_observation(
    expected: shared::sealed_object::ContentBinding,
    source: RawHandle,
    deadline: AbsoluteDeadline,
) -> Result<(), Error> {
    unsafe {
        check_source_observation_with(expected, source, deadline, &mut |call| {
            runtime_native::trap::invoke(call)
        })
    }
}

pub(crate) unsafe fn check_source_observation_with(
    expected: shared::sealed_object::ContentBinding,
    source: RawHandle,
    deadline: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), Error> {
    let mut output = [0u8; shared::sealed_object::OBSERVATION_BYTES];
    let call = TrapCall::read_source_observation(source, output.as_mut_ptr() as u64, deadline)
        .map_err(|status| Error::Kernel(KernelCallError::Kernel(status)))?;
    execute(call)
        .and_then(KernelCallSuccess::expect_source_observation)
        .map_err(Error::Kernel)?;
    let actual = shared::sealed_object::Observation::decode(&output).map_err(|_| Error::Body)?;
    if actual.content != expected {
        return Err(Error::Body);
    }
    Ok(())
}

pub(crate) unsafe fn acquire_source_with(
    expected: shared::sealed_object::ContentBinding,
    process_self: RawHandle,
    clock: RawHandle,
    package_endpoint: RawHandle,
    owner_page: *mut u8,
    request_ticks: u64,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawHandle, Error> {
    if owner_page.is_null() || owner_page as usize % PAGE_BYTES != 0 || request_ticks == 0 {
        return Err(Error::Body);
    }
    expected.validate().map_err(|_| Error::Body)?;
    let request = receipt::Request::AcquireSource {
        revision: expected.publication.revision,
        object_index: expected.object_index,
    };
    let reply = unsafe {
        invoke_with_deadline(
            request,
            process_self,
            clock,
            package_endpoint,
            owner_page,
            request_ticks,
            end,
            execute,
        )
    }?;
    if reply.status() != receipt::Status::Success {
        return Err(Error::Provider(reply.status()));
    }
    if reply.inline_words() != [expected.byte_length, expected.maximum_permissions] {
        return Err(Error::Body);
    }
    reply
        .source_handle()
        .ok_or(Error::Protocol(receipt::Error::Shape))
}

/// Copy one DescribeCatalog observation through the sealed owner window and rebind it to
/// `expected`. `Status::Unavailable` is a legitimate provider answer, not Success and not absence
/// of a catalog object.
///
/// # Safety
/// The assembler Entry must validate these live ProcessSelf/Clock/Package Endpoint handles, the
/// current role/generation and the exclusive assembler domain before calling. `owner_page` must
/// be the exact live page-aligned, 64 KiB Ordinary RW MM owner mapping for `buffer`. The sole
/// caller owns it without aliases or outstanding invocations. No Rust reference to the owner page
/// may span an invocation. On any error the page is not an observation; do not parse it.
#[cfg(target_os = "scriptos")]
pub unsafe fn describe_catalog(
    expected: CatalogBinding,
    process_self: RawHandle,
    clock: RawHandle,
    package_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *mut u8,
    request_ticks: u64,
) -> Result<Observation, Error> {
    unsafe {
        describe_catalog_with(
            expected,
            process_self,
            clock,
            package_endpoint,
            buffer,
            owner_page,
            request_ticks,
            &mut |call| {
                // SAFETY: the helper keeps its descriptor and exclusive catalog owner page
                // alive across each synchronous call.
                runtime_native::trap::invoke(call)
            },
        )
    }
}

pub(crate) unsafe fn describe_catalog_with(
    expected: CatalogBinding,
    process_self: RawHandle,
    clock: RawHandle,
    package_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *mut u8,
    request_ticks: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<Observation, Error> {
    if owner_page.is_null() || owner_page as usize % PAGE_BYTES != 0 || request_ticks == 0 {
        return Err(Error::Body);
    }
    let request = receipt::Request::DescribeCatalog {
        buffer_offset: 0,
        buffer,
    };
    let reply = unsafe {
        invoke(
            request,
            process_self,
            clock,
            package_endpoint,
            owner_page,
            request_ticks,
            execute,
        )
    }?;
    if reply.status() != receipt::Status::Success {
        return Err(Error::Provider(reply.status()));
    }
    let copied = request.success_copy_bytes(reply) as usize;
    if copied == 0 || copied > WINDOW_BYTES {
        return Err(Error::Body);
    }
    // SAFETY: TakeResult plus both closes completed with successful original delivery. The
    // bounded copy ends before any later trap; failed statuses never reach this parse.
    let bytes = unsafe { core::slice::from_raw_parts(owner_page, copied) };
    Observation::parse(expected, bytes).map_err(Error::Protocol)
}

/// Copy the bound catalog named by `expected` through the same 64 KiB owner window into
/// `destination`. This does not allocate and does not retain a mapping.
///
/// # Safety
/// Same owner-window and exclusive-lifetime contract as [`describe_catalog`].
#[cfg(target_os = "scriptos")]
pub unsafe fn read_catalog_range(
    expected: CatalogBinding,
    process_self: RawHandle,
    clock: RawHandle,
    package_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *mut u8,
    request_ticks: u64,
    destination: &mut [u8],
) -> Result<usize, Error> {
    unsafe {
        read_catalog_range_with(
            expected,
            process_self,
            clock,
            package_endpoint,
            buffer,
            owner_page,
            request_ticks,
            destination,
            &mut |call| {
                // SAFETY: the helper keeps its descriptor and exclusive catalog owner page
                // alive across each synchronous call.
                runtime_native::trap::invoke(call)
            },
        )
    }
}

pub(crate) unsafe fn read_catalog_range_with(
    expected: CatalogBinding,
    process_self: RawHandle,
    clock: RawHandle,
    package_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *mut u8,
    request_ticks: u64,
    destination: &mut [u8],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<usize, Error> {
    let length = expected.byte_length() as usize;
    if (destination.len() as u64) < expected.byte_length()
        || owner_page.is_null()
        || owner_page as usize % PAGE_BYTES != 0
        || request_ticks == 0
    {
        return Err(Error::Body);
    }
    let mut offset = 0usize;
    while offset < length {
        let chunk = core::cmp::min(WINDOW_BYTES, length - offset) as u64;
        let request = receipt::Request::ReadCatalogRange {
            catalog_offset: offset as u64,
            requested_bytes: chunk,
            buffer_offset: 0,
            buffer,
        };
        let reply = unsafe {
            invoke(
                request,
                process_self,
                clock,
                package_endpoint,
                owner_page,
                request_ticks,
                execute,
            )
        }?;
        if reply.status() != receipt::Status::Success {
            return Err(Error::Provider(reply.status()));
        }
        let [total, copied] = reply.inline_words();
        if total != expected.byte_length()
            || copied == 0
            || copied > chunk
            || (offset as u64)
                .checked_add(copied)
                .is_none_or(|end| end > total)
        {
            return Err(Error::Body);
        }
        let copied = copied as usize;
        // SAFETY: successful original terminal delivery restored this owner mapping. The bounded
        // copy ends before the next invocation; check_catalog verifies the assembled object.
        let bytes = unsafe { core::slice::from_raw_parts(owner_page, copied) };
        destination[offset..offset + copied].copy_from_slice(bytes);
        offset += copied;
    }
    expected
        .check_catalog(expected.store_id(), &destination[..length])
        .map_err(|error| match error {
            shared::bootstrap_catalog::Error::Binding => Error::Protocol(receipt::Error::Binding),
            _ => Error::Body,
        })?;
    Ok(length)
}

/// Check every immutable input of the independent machine catalog through the original
/// Package owner and verify every provenance slot under the separately approved current
/// policy. This produces byte/signature facts, not composition, Assembly or launch authority.
///
/// # Safety
/// Same exclusive 64 KiB owner-window contract as `describe_catalog`. `destination` is
/// separate private scratch of at least PackageRecord::MAX_BYTES, never the transferred window.
#[cfg(target_os = "scriptos")]
pub unsafe fn check_package_inputs(
    inputs: PackageBootProvisioning<'_>,
    buffer: RawHandle,
    owner_page: *mut u8,
    destination: &mut [u8],
) -> Result<(), Error> {
    use shared::system_boot::*;
    let handles = assembler_initial_handles();
    unsafe {
        check_package_inputs_with(
            inputs,
            handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
            handles[ASSEMBLER_CLOCK_SLOT as usize],
            handles[ASSEMBLER_PACKAGE_CLIENT_SLOT as usize],
            buffer,
            owner_page,
            ASSEMBLER_CALL_DEADLINE_TICKS,
            destination,
            &mut |call| runtime_native::trap::invoke(call),
        )
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn check_package_inputs_with(
    inputs: PackageBootProvisioning<'_>,
    process_self: RawHandle,
    clock: RawHandle,
    package_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *mut u8,
    request_ticks: u64,
    destination: &mut [u8],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), Error> {
    unsafe {
        check_package_inputs_into(
            inputs,
            process_self,
            clock,
            package_endpoint,
            buffer,
            owner_page,
            request_ticks,
            destination,
            &mut VerifyOnly,
            execute,
        )
    }
}

trait InputSink {
    fn begin(&mut self, _end: AbsoluteDeadline, _scratch: &[u8]) -> Result<(), Error> {
        Ok(())
    }
    fn catalog(
        &mut self,
        _bytes: &[u8],
        _publications: &[receipt::NodePublication],
    ) -> Result<(), Error> {
        Ok(())
    }
    fn package(
        &mut self,
        _record: &shared::package_record::PackageRecord<'_>,
    ) -> Result<(), Error> {
        Ok(())
    }
    fn content(&mut self, _index: usize, _offset: usize, _bytes: &[u8]) -> Result<(), Error> {
        Ok(())
    }
    fn provenance(&mut self, _bytes: &[u8]) -> Result<(), Error> {
        Ok(())
    }
    fn finish(&mut self, _inputs: PackageBootProvisioning<'_>) -> Result<(), Error> {
        Ok(())
    }
}
struct VerifyOnly;
impl InputSink for VerifyOnly {}

/// Materialize exact original inputs in forest-node order and run the existing full Native
/// graph and catalog Action checks. A selected source also passes the original static
/// Namespace/composition/Action checks against independent machine inputs; no runtime
/// Namespace, Assembly or launch authority is published.
/// `bind_outer` binds/clears the sole allocator's MM deadline; its allocations must use that
/// same end. No allocator borrow may span this call, and all temporary inputs are dropped
/// before return. The owner-window and scratch safety contract is [`check_package_inputs`].
#[cfg(all(target_os = "scriptos", feature = "package-verification"))]
pub unsafe fn check_package_graph(
    inputs: PackageBootProvisioning<'_>,
    selection: Option<shared::boot_native_source::BootNativeSourceSelection>,
    buffer: RawHandle,
    owner_page: *mut u8,
    destination: &mut [u8],
    bind_outer: &mut impl FnMut(Option<AbsoluteDeadline>) -> Result<(), KernelCallError>,
) -> Result<Option<CollectedAssembly>, Error> {
    use shared::system_boot::*;
    let handles = assembler_initial_handles();
    unsafe {
        check_package_graph_with(
            inputs,
            selection,
            handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
            handles[ASSEMBLER_CLOCK_SLOT as usize],
            handles[ASSEMBLER_PACKAGE_CLIENT_SLOT as usize],
            buffer,
            owner_page,
            ASSEMBLER_CALL_DEADLINE_TICKS,
            destination,
            bind_outer,
            &mut |call| runtime_native::trap::invoke(call),
        )
    }
}

#[cfg(any(feature = "package-verification", test))]
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn check_package_graph_with(
    inputs: PackageBootProvisioning<'_>,
    selection: Option<shared::boot_native_source::BootNativeSourceSelection>,
    process_self: RawHandle,
    clock: RawHandle,
    package_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *mut u8,
    request_ticks: u64,
    destination: &mut [u8],
    bind_outer: &mut impl FnMut(Option<AbsoluteDeadline>) -> Result<(), KernelCallError>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<Option<CollectedAssembly>, Error> {
    let mut sink = CollectedInputs {
        bind_outer,
        bound: false,
        selection,
        source: alloc::vec::Vec::new(),
        catalog: alloc::vec::Vec::new(),
        packages: alloc::vec::Vec::new(),
        publications: alloc::vec::Vec::new(),
        assembly: None,
    };
    let result = unsafe {
        check_package_inputs_into(
            inputs,
            process_self,
            clock,
            package_endpoint,
            buffer,
            owner_page,
            request_ticks,
            destination,
            &mut sink,
            execute,
        )
    };
    // All checker/window borrows are gone; the candidate owns its private immutable inputs.
    // Clearing cannot retire an unknown MM request: the original client rejects this update
    // while a request is pending.
    let bound = sink.bound;
    // This is only private immutable bytes. The final Package clock check must succeed
    // before they escape, and clearing the original MM binding must succeed as well.
    let assembly = if result.is_ok() {
        sink.assembly.take()
    } else {
        None
    };
    drop(sink);
    if bound {
        bind_outer(None).map_err(Error::Kernel)?;
    }
    result.map(|()| assembly)
}

/// Original source and canonical Assembly record after the complete Package/graph check.
/// These private byte facts grant no publication, activation or launch authority.
#[cfg(any(feature = "package-verification", test))]
#[derive(Debug, PartialEq, Eq)]
pub struct CollectedAssembly {
    record: alloc::vec::Vec<u8>,
    source: alloc::vec::Vec<u8>,
    catalog: alloc::vec::Vec<u8>,
    packages: alloc::vec::Vec<OwnedPackage>,
    publications: alloc::vec::Vec<receipt::NodePublication>,
    user_scope: Option<shared::caller_user_scope::UserScope>,
    correspondence:
        Option<package_native_core::native_deployment_bindings::NativeCorrespondenceProjection>,
    actions: alloc::vec::Vec<CollectedAction>,
    launches: alloc::vec::Vec<CollectedLaunch>,
}

/// Same-checker output for the selected target. These bytes do not mint Source or LA grants.
#[cfg(any(feature = "package-verification", test))]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CollectedLaunch {
    pub instance: u16,
    pub limits: shared::resource_policy::ResourceLimits,
    pub projection: alloc::vec::Vec<u8>,
    pub sources: alloc::vec::Vec<shared::sealed_object::ContentBinding>,
    pub startup_contract: Option<shared::startup_abi::EntryContractId>,
    pub environment_keys: alloc::vec::Vec<alloc::string::String>,
    pub environment_maximum: u32,
    pub process_self_slot: u32,
    pub process_self_rights: u64,
    pub namespace_slot: u32,
    pub namespace_rights: u64,
    pub initial_extras: alloc::vec::Vec<shared::namespace::InitialHandleSpec>,
    pub named_grants: alloc::vec::Vec<(u32, shared::boot_native_source::NamedGrantSource)>,
    pub providers: alloc::vec::Vec<CollectedProvider>,
    pub service_clients: alloc::vec::Vec<CollectedServiceClient>,
    pub namespace: crate::assembler_namespace::NamespaceContentView,
}

#[cfg(any(feature = "package-verification", test))]
impl CollectedLaunch {
    /// StartupData values from this exact checker output, shared by Assembler and MM's own
    /// independent checker. The SourceId is known after the original Source was constructed.
    pub(crate) fn service_configuration(
        &self,
        source: [u8; 32],
    ) -> Result<alloc::vec::Vec<u8>, Error> {
        let mut output = alloc::vec::Vec::new();
        if self.providers.is_empty() && self.service_clients.is_empty() {
            return Ok(output);
        }
        let mut clients = alloc::vec::Vec::new();
        for provider in &self.providers {
            for client in &provider.clients {
                clients.try_reserve(1).map_err(|_| Error::Capacity)?;
                clients.push(shared::service_bindings::ServiceClientBinding {
                    provider_slot: provider.target_slot,
                    client: shared::caller_source::CallerSource::new(source, client.instance)
                        .ok_or(Error::Body)?,
                    client_slot: client.target_slot,
                });
            }
        }
        clients.sort_unstable_by_key(|row| {
            (
                row.provider_slot,
                row.client.source_object_id,
                row.client.instance,
                row.client_slot,
            )
        });
        let bytes = shared::service_bindings::HEADER_BYTES
            .checked_add(
                clients
                    .len()
                    .checked_mul(shared::service_bindings::CLIENT_BYTES)
                    .ok_or(Error::Capacity)?,
            )
            .ok_or(Error::Capacity)?;
        output
            .try_reserve_exact(bytes)
            .map_err(|_| Error::Capacity)?;
        output.resize(bytes, 0);
        shared::service_bindings::ServiceBindings::encode(
            shared::caller_source::CallerSource::new(source, self.instance).ok_or(Error::Body)?,
            &clients,
            &mut output,
        )
        .ok_or(Error::Body)?;
        Ok(output)
    }
}

#[cfg(any(feature = "package-verification", test))]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CollectedProvider {
    pub target_slot: u32,
    pub interface_id: [u64; 2],
    pub interface_revision: u32,
    pub contract_digest: [u8; 32],
    pub effective: alloc::vec::Vec<shared::invocation_policy::InvocationPolicyRuleProfile>,
    pub clients: alloc::vec::Vec<package_native_core::native_capability_bindings::SlotRef>,
    pub client_rights: u64,
}

#[cfg(any(feature = "package-verification", test))]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CollectedServiceClient {
    pub target_slot: u32,
    pub provider_instance: u16,
    pub provider_slot: u32,
}

#[cfg(any(feature = "package-verification", test))]
fn checked_named_grant_source(
    selection: shared::boot_native_source::BootNativeSourceSelection,
    named: package_native_core::initial_capability_bindings::GrantRef<'_>,
    object: package_native_core::initial_capability_bindings::GrantObject,
) -> Option<shared::boot_native_source::NamedGrantSource> {
    let owner = selection.owner_policy();
    if named.workspace != owner.workspace || named.deployment != owner.assembler_deployment {
        return None;
    }
    selection.named_grants().find(|source| {
        source.grant == named.grant
            && source.object == object.object
            && source.kind == object.kind
            && object.interface
                == match source.kind {
                    shared::kernel_abi::HandleType::Clock => None,
                    _ => Some(shared::package_service_requirements::ServiceRequirement {
                        interface_id: source.interface_id,
                        interface_revision: source.interface_revision,
                        contract_digest: source.contract_digest,
                    }),
                }
    })
}

#[cfg(any(feature = "package-verification", test))]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CollectedAction {
    pub name: alloc::string::String,
    pub realm: package_native_core::initial_capability_bindings::DeploymentRealm,
    pub instance: u16,
}

#[cfg(any(feature = "package-verification", test))]
impl CollectedAssembly {
    pub(crate) fn user_scope(&self) -> Option<shared::caller_user_scope::UserScope> {
        self.user_scope
    }
    pub(crate) fn record(&self) -> &[u8] {
        &self.record
    }
    pub(crate) fn source(&self) -> &[u8] {
        &self.source
    }

    pub(crate) fn catalog(&self) -> &[u8] {
        &self.catalog
    }

    /// Complete original inputs in catalog forest order, not selected-source ordinal order.
    pub(crate) fn packages(&self) -> &[OwnedPackage] {
        &self.packages
    }

    pub(crate) fn correspondence(
        &self,
    ) -> Option<&package_native_core::native_deployment_bindings::NativeCorrespondenceProjection>
    {
        self.correspondence.as_ref()
    }

    pub(crate) fn actions(&self) -> &[CollectedAction] {
        &self.actions
    }

    pub(crate) fn launch(&self) -> Option<&CollectedLaunch> {
        self.launches.first()
    }

    pub(crate) fn launch_for_instance(&self, instance: u16) -> Option<&CollectedLaunch> {
        self.launches
            .iter()
            .find(|launch| launch.instance == instance)
    }

    #[cfg(test)]
    pub(crate) fn synthetic(record: alloc::vec::Vec<u8>, source: alloc::vec::Vec<u8>) -> Self {
        Self {
            record,
            source,
            catalog: alloc::vec::Vec::new(),
            packages: alloc::vec::Vec::new(),
            publications: alloc::vec::Vec::new(),
            user_scope: None,
            correspondence: None,
            actions: alloc::vec::Vec::new(),
            launches: alloc::vec::Vec::new(),
        }
    }
}

#[cfg(any(feature = "package-verification", test))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OwnedPackage {
    record: alloc::rc::Rc<alloc::vec::Vec<u8>>,
    objects: alloc::rc::Rc<alloc::vec::Vec<alloc::vec::Vec<u8>>>,
    provenance: alloc::rc::Rc<alloc::vec::Vec<u8>>,
}

#[cfg(any(feature = "package-verification", test))]
impl OwnedPackage {
    pub(crate) fn record(&self) -> &[u8] {
        &self.record
    }

    pub(crate) fn objects(&self) -> &[alloc::vec::Vec<u8>] {
        &self.objects
    }

    pub(crate) fn provenance(&self) -> &[u8] {
        &self.provenance
    }
}

#[cfg(any(feature = "package-verification", test))]
struct CollectedInputs<'a, B> {
    bind_outer: &'a mut B,
    bound: bool,
    selection: Option<shared::boot_native_source::BootNativeSourceSelection>,
    source: alloc::vec::Vec<u8>,
    catalog: alloc::vec::Vec<u8>,
    packages: alloc::vec::Vec<OwnedPackage>,
    publications: alloc::vec::Vec<receipt::NodePublication>,
    assembly: Option<CollectedAssembly>,
}

#[cfg(any(feature = "package-verification", test))]
fn copy_private(bytes: &[u8]) -> Result<alloc::vec::Vec<u8>, Error> {
    let mut result = alloc::vec::Vec::new();
    result
        .try_reserve_exact(bytes.len())
        .map_err(|_| Error::Capacity)?;
    result.extend_from_slice(bytes);
    Ok(result)
}

#[cfg(any(feature = "package-verification", test))]
impl<B: FnMut(Option<AbsoluteDeadline>) -> Result<(), KernelCallError>> InputSink
    for CollectedInputs<'_, B>
{
    fn begin(&mut self, end: AbsoluteDeadline, scratch: &[u8]) -> Result<(), Error> {
        (self.bind_outer)(Some(end)).map_err(Error::Kernel)?;
        self.bound = true;
        if let Some(selection) = self.selection {
            let bytes = scratch
                .get(..selection.source_bytes() as usize)
                .ok_or(Error::Body)?;
            selection.check_source(bytes).map_err(|_| Error::Body)?;
            // The original allocator is bound before copying private scratch. No borrow of
            // an Ordinary owner page survives allocation or the next Package/MM call.
            self.source = copy_private(bytes)?;
        }
        Ok(())
    }
    fn catalog(
        &mut self,
        bytes: &[u8],
        publications: &[receipt::NodePublication],
    ) -> Result<(), Error> {
        self.catalog = copy_private(bytes)?;
        self.publications
            .try_reserve_exact(publications.len())
            .map_err(|_| Error::Capacity)?;
        self.publications.extend_from_slice(publications);
        let count = shared::bootstrap_catalog::Catalog::parse(bytes)
            .map_err(|_| Error::Body)?
            .forest()
            .node_count();
        self.packages
            .try_reserve_exact(count)
            .map_err(|_| Error::Capacity)
    }
    fn package(&mut self, record: &shared::package_record::PackageRecord<'_>) -> Result<(), Error> {
        // Keep the exact verified winner, including storage/policy/provenance mappings.
        // The manifest remains a borrowed view of this sole record copy.
        let owned_record = copy_private(record.as_bytes())?;
        let mut objects = alloc::vec::Vec::new();
        objects
            .try_reserve_exact(record.manifest().counts()[0])
            .map_err(|_| Error::Capacity)?;
        for index in 0..record.manifest().counts()[0] {
            let length = record
                .manifest()
                .object(index)
                .ok_or(Error::Body)?
                .byte_length as usize;
            let mut bytes = alloc::vec::Vec::new();
            bytes
                .try_reserve_exact(length)
                .map_err(|_| Error::Capacity)?;
            bytes.resize(length, 0);
            objects.push(bytes);
        }
        self.packages.push(OwnedPackage {
            record: alloc::rc::Rc::new(owned_record),
            objects: alloc::rc::Rc::new(objects),
            provenance: alloc::rc::Rc::new(alloc::vec::Vec::new()),
        });
        Ok(())
    }
    fn content(&mut self, index: usize, offset: usize, bytes: &[u8]) -> Result<(), Error> {
        // All storage was allocated from private record metadata before the range query.
        // Copying the transferred window performs no allocation or MM call.
        let package = self.packages.last_mut().ok_or(Error::Body)?;
        let objects = alloc::rc::Rc::get_mut(&mut package.objects).ok_or(Error::Capacity)?;
        let object = objects.get_mut(index).ok_or(Error::Body)?;
        object[offset..offset + bytes.len()].copy_from_slice(bytes);
        Ok(())
    }
    fn provenance(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let package = self.packages.last_mut().ok_or(Error::Body)?;
        package.provenance = alloc::rc::Rc::new(copy_private(bytes)?);
        Ok(())
    }
    fn finish(&mut self, inputs: PackageBootProvisioning<'_>) -> Result<(), Error> {
        use package_native_core::dependency_bindings::PackageInput;
        let objects: alloc::vec::Vec<alloc::vec::Vec<&[u8]>> = self
            .packages
            .iter()
            .map(|p| p.objects.iter().map(|o| o.as_slice()).collect())
            .collect();
        let packages: alloc::vec::Vec<_> = self
            .packages
            .iter()
            .zip(&objects)
            .map(|(p, objects)| {
                let record = shared::package_record::PackageRecord::parse(&p.record)
                    .map_err(|_| Error::Body)?;
                Ok(PackageInput {
                    manifest: record.manifest_bytes(),
                    objects,
                    provenance: &p.provenance,
                })
            })
            .collect::<Result<_, Error>>()?;
        let catalog = inputs
            .binding()
            .check_catalog(inputs.binding().store_id(), &self.catalog)
            .map_err(|_| Error::Body)?;
        let keys = inputs.trusted_keys().map_err(|_| Error::Body)?;
        check_complete_catalog(
            &catalog,
            &packages,
            inputs.trust_policy_epoch(),
            &keys[..inputs.key_count()],
        )?;
        if let Some(selection) = self.selection {
            let record = collect_assembly_record(
                inputs.binding().store_id(),
                selection,
                &self.source,
                &self.publications,
            )?;
            let (correspondence, actions, launches) = check_selected_source(
                selection,
                inputs.binding().store_id(),
                &self.source,
                &record,
                catalog.forest(),
                &packages,
                inputs.trust_policy_epoch(),
                &keys[..inputs.key_count()],
            )?;
            self.assembly = Some(CollectedAssembly {
                record,
                source: core::mem::take(&mut self.source),
                catalog: core::mem::take(&mut self.catalog),
                packages: core::mem::take(&mut self.packages),
                publications: core::mem::take(&mut self.publications),
                user_scope: None,
                correspondence: Some(correspondence),
                actions,
                launches,
            });
        }
        Ok(())
    }
}

/// Instantiate the machine-approved shell action for one actual imported User LA.
/// `scope` must come from the original ProcessSelf import, not a service request payload.
/// Kernel creator Validate independently re-reads that actual LA before any target effect.
#[cfg(any(feature = "package-verification", test))]
pub(crate) fn collect_user_shell(
    approved: PackageBootProvisioning<'_>,
    selection: shared::boot_native_source::BootNativeSourceSelection,
    retained: &CollectedAssembly,
    scope: shared::caller_user_scope::UserScope,
) -> Result<CollectedAssembly, Error> {
    collect_user_action(approved, selection, retained, scope, "shell")
}

#[cfg(any(feature = "package-verification", test))]
pub(crate) fn collect_user_action(
    approved: PackageBootProvisioning<'_>,
    selection: shared::boot_native_source::BootNativeSourceSelection,
    retained: &CollectedAssembly,
    scope: shared::caller_user_scope::UserScope,
    name: &str,
) -> Result<CollectedAssembly, Error> {
    let shell = name == "shell";
    let environment = name == "env";
    let file = shared::file_actions::Command::parse(name).is_some();
    use package_native_core::{
        dependency_bindings::{DependencyBindings, PackageInput},
        external_views::ExternalViews,
        initial_capability_bindings::{
            Deployment, DeploymentRealm, GrantChoice, GrantLimits, GrantObject, GrantRef,
            SlotChoice, Source,
        },
        namespace_bindings::{
            ActionView, ActionVisibility, NamespaceBindings, NamespaceInput, TmpPolicy,
        },
        native_capability_bindings::{InstanceInput, NativeCapabilityBindings},
        native_deployment_bindings::{NativeAction, NativeDeploymentBindings, UserLimits},
        state_bindings::{self, StateBindings},
    };
    if scope.workspace != selection.workspace()
        || scope.generation != selection.workspace_generation()
        || shared::caller_user_scope::UserScope::from_words(scope.words()).is_none()
    {
        return Err(Error::Body);
    }
    let owner = selection.owner_policy();
    let catalog = approved
        .binding()
        .check_catalog(approved.binding().store_id(), &retained.catalog)
        .map_err(|_| Error::Body)?;
    let objects: alloc::vec::Vec<alloc::vec::Vec<&[u8]>> = retained
        .packages
        .iter()
        .map(|p| p.objects.iter().map(|o| o.as_slice()).collect())
        .collect();
    let packages: alloc::vec::Vec<_> = retained
        .packages
        .iter()
        .zip(&objects)
        .map(|(p, objects)| {
            let record =
                shared::package_record::PackageRecord::parse(&p.record).map_err(|_| Error::Body)?;
            Ok(PackageInput {
                manifest: record.manifest_bytes(),
                objects,
                provenance: &p.provenance,
            })
        })
        .collect::<Result<_, Error>>()?;
    let keys = approved.trusted_keys().map_err(|_| Error::Body)?;
    let keys = &keys[..approved.key_count()];
    check_complete_catalog(&catalog, &packages, approved.trust_policy_epoch(), keys)?;
    let action_index = (0..catalog.action_count())
        .find(|&i| catalog.action(i).is_some_and(|a| a.name == name))
        .ok_or(Error::Body)?;
    let action = catalog.action(action_index).ok_or(Error::Body)?;
    let root = catalog.forest().root(action_index).ok_or(Error::Body)?;
    let graph = DependencyBindings::check_forest(
        catalog.forest(),
        &packages,
        approved.trust_policy_epoch(),
        keys,
    )
    .map_err(|_| Error::Body)?;
    let contract = graph
        .entry_contract(root, action.entry)
        .map_err(|_| Error::Body)?;
    if shell || environment || file {
        let expected = if shell {
            shared::shell_entry::ENTRY_ID
        } else if environment {
            shared::environment_actions::ENTRY_ID
        } else {
            shared::file_actions::ENTRY_ID
        };
        if contract.id() != expected
            || contract.slot_count() != shared::shell_entry::entry_slots().len()
        {
            return Err(Error::Body);
        }
    } else if contract.slot_count() != 2 {
        return Err(Error::Body);
    }
    let scoped: alloc::vec::Vec<_> = packages
        .iter()
        .map(|p| state_bindings::PackageInput {
            manifest: p.manifest,
            objects: p.objects,
            workspace: owner.workspace,
            user: Some(scope.user),
        })
        .collect();
    let states = StateBindings::check(&scoped, &[]).map_err(|_| Error::Body)?;
    let external = ExternalViews::check(&[]).map_err(|_| Error::Body)?;
    let namespace = NamespaceBindings::check(
        &graph,
        &states,
        &external,
        NamespaceInput {
            node: root,
            workspace: owner.workspace,
            user: Some(scope.user),
            deployment: name,
            actions: ActionView {
                assembler_deployment: owner.assembler_deployment,
                visibility: ActionVisibility::AllAuthorized,
            },
            tmp: TmpPolicy {
                max_bytes: 0,
                max_entries: 0,
            },
            aliases: &[],
            data: &[],
            mounts: &[],
        },
    )
    .map_err(|_| Error::Body)?;
    let extra = if shell {
        shared::shell_entry::initial_handle_specs()
    } else if environment {
        shared::environment_actions::initial_handle_specs()
    } else {
        shared::file_actions::initial_handle_specs()
    };
    let choices: alloc::vec::Vec<_> = (0..contract.slot_count())
        .map(|i| {
            let slot = contract.slot(i).unwrap();
            let rights = match i {
                0 => {
                    shared::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER
                        | if shell {
                            shared::kernel_abi::PROCESS_RIGHT_CREATE_BYTE_CHANNEL
                        } else {
                            0
                        }
                }
                1 => {
                    shared::namespace::RIGHT_READ
                        | if shell || environment || file {
                            shared::namespace::RIGHT_REPORT_NODE_READY
                        } else {
                            0
                        }
                        | if shell {
                            shared::namespace::RIGHT_USER_ACTION
                        } else {
                            0
                        }
                }
                _ => extra[i - 2].rights,
            };
            let source = match slot.target_slot {
                0 => Source::ProcessSelf,
                1 => Source::Namespace,
                2 | 8 => {
                    let grant = if slot.target_slot == 2 {
                        shared::uart_driver::UART_CLOCK_GRANT
                    } else {
                        shared::system_boot::ASSEMBLER_ORDINARY_MEMORY_GRANT
                    };
                    Source::NamedGrant {
                        grant: GrantRef {
                            workspace: owner.workspace,
                            deployment: owner.assembler_deployment,
                            grant,
                        },
                        object: GrantObject {
                            object: grant,
                            kind: slot.kind,
                            interface: slot.interface,
                        },
                        mode: shared::kernel_abi::TransferMode::Move,
                    }
                }
                _ => Source::Caller {
                    mode: shared::kernel_abi::TransferMode::Move,
                },
            };
            SlotChoice {
                target_slot: slot.target_slot,
                grant: Some(GrantChoice {
                    source,
                    limits: GrantLimits {
                        rights,
                        operation_budget: 1,
                        max_lease_ticks: scope.expires,
                        delegation_depth: 0,
                    },
                }),
            }
        })
        .collect();
    let environment_keys = shared::shell_entry::environment_keys();
    let capabilities = NativeCapabilityBindings::check(
        &graph,
        &[InstanceInput {
            root,
            entry: action.entry,
            executable: action.executable,
            deployment: Deployment {
                workspace: owner.workspace,
                realm: DeploymentRealm::User(scope.user),
                key: name,
            },
            namespace: &namespace,
            uses: &[],
            policies: &[],
            choices: &choices,
            environment: if shell {
                shared::environment_policy::EnvironmentPolicy::CallerView {
                    visible_keys: &environment_keys,
                    maximum_block_bytes: shared::environment_service::BLOCK_MAX as u32,
                }
            } else {
                shared::environment_policy::EnvironmentPolicy::NoEnvironment
            },
        }],
        &[],
    )
    .map_err(|_| Error::Body)?;
    let limits = shared::resource_policy::ResourceLimits {
        processes: 1,
        threads: 1,
        handle_entries: if shell { 32 } else { 16 },
        inbound_invocations: 0,
        ..selection.limits()
    };
    let deployment = NativeDeploymentBindings::check(
        &capabilities,
        &[owner],
        &[UserLimits {
            workspace: owner.workspace,
            user: scope.user,
            limits: owner.limits,
        }],
        &[limits],
        &[NativeAction { name, instance: 0 }],
        &[],
    )
    .map_err(|_| Error::Body)?;
    let source = deployment
        .workspace_selection_projection(owner)
        .map_err(|_| Error::Body)?;
    let action = deployment
        .action_reference(owner, DeploymentRealm::User(scope.user), name)
        .map_err(|_| Error::Body)?;
    let record = collect_assembly_record(
        approved.binding().store_id(),
        selection,
        &source,
        &retained.publications,
    )?;
    let target = shared::native_action::NativeTargetReference {
        assembly_object_id: shared::raw_store::raw_store_object_id(&record),
        action,
    };
    let (correspondence, actions, launches) = check_target_source_for_scope_with(
        selection,
        target,
        approved.binding().store_id(),
        &source,
        &record,
        catalog.forest(),
        &packages,
        approved.trust_policy_epoch(),
        keys,
        false,
        Some(scope),
        |_, launch, _| Ok(alloc::vec![launch]),
    )?;
    let mut copied = alloc::vec::Vec::new();
    copied
        .try_reserve_exact(retained.packages.len())
        .map_err(|_| Error::Capacity)?;
    copied.extend(retained.packages.iter().cloned());
    Ok(CollectedAssembly {
        record,
        source,
        catalog: copy_private(&retained.catalog)?,
        packages: copied,
        publications: retained.publications.clone(),
        user_scope: Some(scope),
        correspondence: Some(correspondence),
        actions,
        launches,
    })
}

/// Original complete catalog gate, shared by assembler and MM. Callers independently bind
/// the catalog and supply their own current policy; no assembler result authorizes MM.
#[cfg(any(feature = "package-verification", test))]
pub(crate) fn check_complete_catalog(
    catalog: &shared::bootstrap_catalog::Catalog<'_>,
    packages: &[package_native_core::dependency_bindings::PackageInput<'_>],
    epoch: u64,
    keys: &[shared::build_provenance::TrustedProvenanceKey],
) -> Result<(), Error> {
    let graph = package_native_core::dependency_bindings::DependencyBindings::check_forest(
        catalog.forest(),
        packages,
        epoch,
        keys,
    )
    .map_err(|_| Error::Body)?;
    for index in 0..catalog.action_count() {
        let action = catalog.action(index).ok_or(Error::Body)?;
        let node = catalog.forest().root(index).ok_or(Error::Body)?;
        graph
            .entry_contract(node, action.entry)
            .map_err(|_| Error::Body)?;
        graph
            .native_code_closure(node, action.entry, action.executable)
            .map_err(|_| Error::Body)?;
    }
    Ok(())
}

#[cfg(any(feature = "package-verification", test))]
fn collect_assembly_record(
    store: [u8; 32],
    selection: shared::boot_native_source::BootNativeSourceSelection,
    source: &[u8],
    observed: &[receipt::NodePublication],
) -> Result<alloc::vec::Vec<u8>, Error> {
    use package_native_core::native_deployment_bindings::WorkspaceSelectionProjection;
    use shared::native_assembly::{self, NativeAssemblyRecord, RecordInput};
    let projection = WorkspaceSelectionProjection::parse(source).map_err(|_| Error::Body)?;
    let mut rows: alloc::vec::Vec<receipt::NodePublication> = alloc::vec::Vec::new();
    rows.try_reserve_exact(projection.forest().node_count())
        .map_err(|_| Error::Capacity)?;
    for index in 0..projection.forest().node_count() {
        let revision = projection
            .forest()
            .node(index)
            .ok_or(Error::Body)?
            .revision();
        let mut found = None;
        for row in observed.iter().filter(|row| row.revision == revision) {
            if found.is_some_and(|prior| prior != *row) {
                return Err(Error::Body);
            }
            found = Some(*row);
        }
        let row = found.ok_or(Error::Body)?;
        if rows.iter().any(|prior| prior.revision == revision) {
            continue;
        }
        // At most the original 64 forest nodes. Insertion preserves canonical revision
        // order without introducing another generic sort into the Native call graph.
        let position = rows
            .iter()
            .position(|prior| prior.revision > revision)
            .unwrap_or(rows.len());
        rows.insert(position, row);
    }
    let mut bytes = alloc::vec::Vec::new();
    let length = native_assembly::HEADER_BYTES + rows.len() * native_assembly::PUBLICATION_BYTES;
    bytes
        .try_reserve_exact(length)
        .map_err(|_| Error::Capacity)?;
    bytes.resize(length, 0);
    native_assembly::encode(
        RecordInput {
            store_id: store,
            workspace: selection.workspace(),
            source_object_id: shared::raw_store::raw_store_object_id(source),
            source_bytes: source.len() as u64,
            publications: &rows,
        },
        &mut bytes,
    )
    .map_err(|_| Error::Body)?;
    let record = NativeAssemblyRecord::parse(&bytes).map_err(|_| Error::Body)?;
    record.check_source(source).map_err(|_| Error::Body)?;
    Ok(bytes)
}

#[cfg(any(feature = "package-verification", test))]
pub(crate) fn check_selected_source(
    selection: shared::boot_native_source::BootNativeSourceSelection,
    expected_store: [u8; 32],
    bytes: &[u8],
    record_bytes: &[u8],
    catalog: &shared::dependency_forest::DependencyForest<'_>,
    packages: &[package_native_core::dependency_bindings::PackageInput<'_>],
    epoch: u64,
    keys: &[shared::build_provenance::TrustedProvenanceKey],
) -> Result<
    (
        package_native_core::native_deployment_bindings::NativeCorrespondenceProjection,
        alloc::vec::Vec<CollectedAction>,
        alloc::vec::Vec<CollectedLaunch>,
    ),
    Error,
> {
    let record = shared::native_assembly::NativeAssemblyRecord::parse(record_bytes)
        .map_err(|_| Error::Body)?;
    let target = shared::native_action::NativeTargetReference {
        assembly_object_id: record.raw_object_id(),
        action: selection.action(),
    };
    check_target_source_with(
        selection,
        target,
        expected_store,
        bytes,
        record_bytes,
        catalog,
        packages,
        epoch,
        keys,
        true,
        |_, launch, mut others| {
            others.try_reserve(1).map_err(|_| Error::Capacity)?;
            others.insert(0, launch);
            Ok(others)
        },
    )
}

/// Consume the complete plan while its checked graph and original PackageInput borrows live.
/// The callback result cannot retain a reference to this local plan or checked deployment.
#[cfg(any(feature = "package-verification", test))]
pub(crate) fn check_target_source_with<R>(
    selection: shared::boot_native_source::BootNativeSourceSelection,
    target: shared::native_action::NativeTargetReference<'_>,
    expected_store: [u8; 32],
    bytes: &[u8],
    record_bytes: &[u8],
    catalog: &shared::dependency_forest::DependencyForest<'_>,
    packages: &[package_native_core::dependency_bindings::PackageInput<'_>],
    epoch: u64,
    keys: &[shared::build_provenance::TrustedProvenanceKey],
    collect_other_launches: bool,
    consume: impl FnOnce(
        &package_native_core::native_load_plan::NativeLoadPlan<'_>,
        CollectedLaunch,
        alloc::vec::Vec<CollectedLaunch>,
    ) -> Result<R, Error>,
) -> Result<
    (
        package_native_core::native_deployment_bindings::NativeCorrespondenceProjection,
        alloc::vec::Vec<CollectedAction>,
        R,
    ),
    Error,
> {
    check_target_source_for_scope_with(
        selection,
        target,
        expected_store,
        bytes,
        record_bytes,
        catalog,
        packages,
        epoch,
        keys,
        collect_other_launches,
        None,
        consume,
    )
}

/// User source bytes are checked against the actual caller-local LA scope, never a payload UserId.
#[cfg(any(feature = "package-verification", test))]
pub(crate) fn check_target_source_for_scope_with<R>(
    selection: shared::boot_native_source::BootNativeSourceSelection,
    target: shared::native_action::NativeTargetReference<'_>,
    expected_store: [u8; 32],
    bytes: &[u8],
    record_bytes: &[u8],
    catalog: &shared::dependency_forest::DependencyForest<'_>,
    packages: &[package_native_core::dependency_bindings::PackageInput<'_>],
    epoch: u64,
    keys: &[shared::build_provenance::TrustedProvenanceKey],
    collect_other_launches: bool,
    scope: Option<shared::caller_user_scope::UserScope>,
    consume: impl FnOnce(
        &package_native_core::native_load_plan::NativeLoadPlan<'_>,
        CollectedLaunch,
        alloc::vec::Vec<CollectedLaunch>,
    ) -> Result<R, Error>,
) -> Result<
    (
        package_native_core::native_deployment_bindings::NativeCorrespondenceProjection,
        alloc::vec::Vec<CollectedAction>,
        R,
    ),
    Error,
> {
    use package_native_core::{
        dependency_bindings::{DependencyBindings, PackageInput},
        external_views::ExternalViews,
        initial_capability_bindings::DeploymentRealm,
        namespace_bindings::NamespaceProjection,
        native_deployment_bindings::WorkspaceSelectionProjection,
        native_load_plan::NativeLoadPlan,
        state_bindings::{self, StateBindings},
    };
    let source = WorkspaceSelectionProjection::parse(bytes).map_err(|_| Error::Body)?;
    let owner = selection.owner_policy();
    let user = match scope {
        None => {
            selection.check_source(bytes).map_err(|_| Error::Body)?;
            None
        }
        Some(scope)
            if shared::caller_user_scope::UserScope::from_words(scope.words()).is_some()
                && scope.workspace == selection.workspace()
                && scope.generation == selection.workspace_generation()
                && target.action.realm == DeploymentRealm::User(scope.user)
                && source.owner() == owner =>
        {
            Some(scope.user)
        }
        _ => return Err(Error::Body),
    };
    let expected_realm = user
        .map(DeploymentRealm::User)
        .unwrap_or(DeploymentRealm::System);
    let record = shared::native_assembly::NativeAssemblyRecord::parse(record_bytes)
        .map_err(|_| Error::Body)?;
    // Canonical source ordinals are not catalog ordinals or host input references. Equal
    // package bytes can occur at distinct graph nodes; the source forest retains those nodes.
    let mut ordered = alloc::vec::Vec::new();
    // Capture the exact retained package-table locator while constructing this checker input.
    // Source forest ordinals and the original catalog's package order are distinct spaces.
    let mut package_nodes = alloc::vec::Vec::new();
    package_nodes
        .try_reserve_exact(source.forest().node_count())
        .map_err(|_| Error::Capacity)?;
    for index in 0..source.forest().node_count() {
        let revision = source.forest().node(index).ok_or(Error::Body)?.revision();
        let original = (0..catalog.node_count())
            .find(|&i| catalog.node(i).is_some_and(|n| n.revision() == revision))
            .ok_or(Error::Body)?;
        let package = packages.get(original).ok_or(Error::Body)?;
        package_nodes.push(u16::try_from(original).map_err(|_| Error::Capacity)?);
        ordered.push(PackageInput {
            manifest: package.manifest,
            objects: package.objects,
            provenance: package.provenance,
        });
    }
    let graph = DependencyBindings::check_forest(source.forest(), &ordered, epoch, keys)
        .map_err(|_| Error::Body)?;
    // The accepted machine kind independently scopes ALL canonical source PackageInputs to
    // this SYSTEM owner, with complete empty state and external descriptor sets.
    let scoped: alloc::vec::Vec<_> = ordered
        .iter()
        .map(|p| state_bindings::PackageInput {
            manifest: p.manifest,
            objects: p.objects,
            workspace: owner.workspace,
            user,
        })
        .collect();
    let states = StateBindings::check(&scoped, &[]).map_err(|_| Error::Body)?;
    let external = ExternalViews::check(&[]).map_err(|_| Error::Body)?;
    let mut projections = alloc::vec::Vec::new();
    for instance in source.local_instances() {
        if instance.deployment.workspace != owner.workspace
            || instance.deployment.realm != expected_realm
        {
            return Err(Error::Body);
        }
        let projection =
            NamespaceProjection::parse(instance.namespace, &external).map_err(|_| Error::Body)?;
        if projection.has_external_bindings() {
            return Err(Error::Body);
        }
        projections.push(projection);
    }
    let namespaces: alloc::vec::Vec<_> = source
        .local_instances()
        .iter()
        .zip(&projections)
        .map(|(instance, projection)| {
            projection.check(
                &graph,
                &states,
                &external,
                instance.root,
                instance.deployment,
            )
        })
        .collect::<Result<_, _>>()
        .map_err(|_| Error::Body)?;
    let refs: alloc::vec::Vec<_> = namespaces.iter().collect();
    source
        .with_checked_local(owner, &graph, &refs, |deployment| {
            if user.is_none() {
                selection
                    .check_complete_selection(&deployment.selection_projection())
                    .map_err(|_| Error::Body)?;
            }
            let selected = deployment
                .resolve_action_reference(
                    owner,
                    bytes,
                    if user.is_some() {
                        target.action
                    } else {
                        selection.action()
                    },
                )
                .map_err(|_| Error::Body)?;
            let selected_index = usize::from(selected.instance);
            let selected_initial = deployment.capabilities().instances()[selected_index].initial();
            if user.is_none()
                && (selected_initial.services().contract().id() != selection.entry_contract()
                    || deployment.instances()[selected_index] != selection.limits())
            {
                return Err(Error::Body);
            }
            let plan = NativeLoadPlan::check_target_reference(
                deployment,
                owner,
                expected_store,
                record,
                bytes,
                target,
            )
            .map_err(|_| Error::Body)?;
            let action = deployment
                .resolve_action_reference(owner, bytes, target.action)
                .map_err(|_| Error::Body)?;
            let build_launch = |plan: &NativeLoadPlan<'_>,
                                instance: u16|
             -> Result<CollectedLaunch, Error> {
                let index = usize::from(instance);
                let initial = deployment.capabilities().instances()[index].initial();
                if plan.target() != initial.deployment() {
                    return Err(Error::Body);
                }
                let contract = initial.services().contract();
                let startup_contract = Some(contract.id());
                let (environment_keys, environment_maximum) =
                    match deployment.capabilities().instances()[index].environment() {
                        shared::environment_policy::EnvironmentPolicy::NoEnvironment => {
                            (alloc::vec::Vec::new(), 0)
                        }
                        shared::environment_policy::EnvironmentPolicy::CallerView {
                            visible_keys,
                            maximum_block_bytes,
                        } => {
                            let mut keys = alloc::vec::Vec::new();
                            keys.try_reserve_exact(visible_keys.len())
                                .map_err(|_| Error::Capacity)?;
                            for key in visible_keys {
                                keys.push(alloc::string::String::from(*key));
                            }
                            (keys, maximum_block_bytes)
                        }
                    };
                // All extra sources must have an implemented producer before any launch effect.
                use package_native_core::initial_capability_bindings::Source;
                use shared::entry_contract::{Presence, Purpose};
                let uart = contract.id() == shared::uart_driver::UART_ENTRY_CONTRACT_ID;
                let terminal =
                    contract.id() == shared::terminal_service::TERMINAL_ENTRY_CONTRACT_ID;
                let shell = user.is_some() && contract.id() == shared::shell_entry::ENTRY_ID;
                let file = user.is_some()
                    && contract.id() == shared::file_actions::ENTRY_ID
                    && shared::file_actions::Command::parse(target.action.name).is_some();
                let environment = user.is_some()
                    && contract.id() == shared::environment_actions::ENTRY_ID
                    && target.action.name == "env";
                if user.is_some() && !shell && !file && !environment && contract.slot_count() != 2 {
                    return Err(Error::Body);
                }
                let user_slots = if file {
                    shared::file_actions::entry_slots()
                } else if environment {
                    shared::environment_actions::entry_slots()
                } else {
                    shared::shell_entry::entry_slots()
                };
                let user_extras = if file {
                    shared::file_actions::initial_handle_specs()
                } else if environment {
                    shared::environment_actions::initial_handle_specs()
                } else {
                    shared::shell_entry::initial_handle_specs()
                };
                let terminal_slots = shared::terminal_service::entry_slots();
                let uart_slots =
                    shared::uart_driver::entry_slots(shared::uart_driver::mm_interface());
                let expected_slots = if uart {
                    uart_slots.len()
                } else if terminal {
                    terminal_slots.len()
                } else {
                    contract.slot_count()
                };
                if startup_contract.is_none()
                    || expected_slots < 2
                    || expected_slots > 2 + shared::namespace::MAX_INITIAL_EXTRAS
                    || contract.slot_count() != expected_slots
                    || initial.choices().len() != expected_slots
                {
                    return Err(Error::Body);
                }
                let mut initial_extras = alloc::vec::Vec::new();
                initial_extras
                    .try_reserve_exact(expected_slots - 2)
                    .map_err(|_| Error::Capacity)?;
                let mut providers = alloc::vec::Vec::new();
                let mut service_clients = alloc::vec::Vec::new();
                let mut named_grants = alloc::vec::Vec::new();
                let mut process_self_slot = None;
                let mut process_self_rights = 0;
                let mut namespace_slot = None;
                let mut namespace_rights = 0;
                for (ordinal, choice) in initial.choices().iter().enumerate() {
                    let slot = contract.slot(ordinal).ok_or(Error::Body)?;
                    let grant = choice.grant.ok_or(Error::Body)?;
                    // User grants stay within the provider-issued expiry. SYSTEM's relative
                    // source lease is independent of the short RPC bound; its process lifetime
                    // is capped by the exact held issuer deadline installed by Narrow.
                    if slot.presence != Presence::Required
                        || slot.target_slot != choice.target_slot
                        || grant.limits.operation_budget == 0
                        || grant.limits.delegation_depth != 0
                        || if let Some(scope) = scope {
                            grant.limits.max_lease_ticks == 0
                                || grant.limits.max_lease_ticks > scope.expires
                        } else {
                            grant.limits.max_lease_ticks
                                != shared::system_boot::CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS
                        }
                    {
                        return Err(Error::Body);
                    }
                    match (slot.purpose, grant.source) {
                        (Purpose::ProcessSelf, Source::ProcessSelf)
                            if shared::namespace::valid_initial_process_self_rights(
                                grant.limits.rights,
                            ) && process_self_slot.is_none() =>
                        {
                            process_self_slot = Some(slot.target_slot);
                            process_self_rights = grant.limits.rights;
                        }
                        (Purpose::Namespace, Source::Namespace)
                            if shared::namespace::valid_initial_rights(grant.limits.rights)
                                && namespace_slot.is_none() =>
                        {
                            namespace_slot = Some(slot.target_slot);
                            namespace_rights = grant.limits.rights;
                        }
                        (
                            Purpose::StandardInput
                            | Purpose::StandardOutput
                            | Purpose::StandardError
                            | Purpose::EntrySpecific,
                            Source::Caller {
                                mode: shared::kernel_abi::TransferMode::Move,
                            },
                        ) if (shell && matches!(slot.target_slot, 3..=7))
                            || (file && matches!(slot.target_slot, 3..=6 | 9))
                            || (environment && matches!(slot.target_slot, 3..=5 | 7 | 9)) =>
                        {
                            let expected = user_extras[ordinal - 2];
                            if slot != user_slots[ordinal] || grant.limits.rights != expected.rights
                            {
                                return Err(Error::Body);
                            }
                            initial_extras.push(
                                expected
                                    .with_operation_budget(grant.limits.operation_budget)
                                    .ok_or(Error::Body)?,
                            );
                        }
                        (Purpose::EntrySpecific, source) if (uart || terminal) && ordinal >= 2 => {
                            let expected = if uart {
                                shared::uart_driver::initial_handle_specs()[ordinal - 2]
                            } else {
                                shared::terminal_service::initial_handle_specs()[ordinal - 2]
                            };
                            let expected_slot = if uart {
                                uart_slots[ordinal]
                            } else {
                                terminal_slots[ordinal]
                            };
                            if slot != expected_slot
                                || slot.target_slot != expected.slot
                                || grant.limits.rights != expected.rights
                            {
                                return Err(Error::Body);
                            }
                            match source {
                                Source::NamedGrant {
                                    grant: named,
                                    object,
                                    mode,
                                } if slot.kind == shared::kernel_abi::HandleType::Clock
                                    || slot.kind == shared::kernel_abi::HandleType::Endpoint =>
                                {
                                    let key = if slot.kind == shared::kernel_abi::HandleType::Clock
                                    {
                                        shared::uart_driver::UART_CLOCK_GRANT
                                    } else if uart {
                                        shared::uart_driver::UART_MM_GRANT
                                    } else {
                                        shared::system_boot::ASSEMBLER_ORDINARY_MEMORY_GRANT
                                    };
                                    if named.workspace != owner.workspace
                                        || named.deployment != owner.assembler_deployment
                                        || named.grant != key
                                        || object.object != key
                                        || object.kind != slot.kind
                                        || object.interface != slot.interface
                                        || mode != shared::kernel_abi::TransferMode::Move
                                    {
                                        return Err(Error::Body);
                                    }
                                    named_grants.push((
                                        slot.target_slot,
                                        checked_named_grant_source(selection, named, object)
                                            .ok_or(Error::Body)?,
                                    ));
                                }
                                Source::Caller {
                                    mode: shared::kernel_abi::TransferMode::Move,
                                } if matches!(
                                    slot.kind,
                                    shared::kernel_abi::HandleType::ByteSource
                                        | shared::kernel_abi::HandleType::ByteSink
                                ) => {}
                                _ => return Err(Error::Body),
                            }
                            initial_extras.push(
                                expected
                                    .with_operation_budget(grant.limits.operation_budget)
                                    .ok_or(Error::Body)?,
                            );
                        }
                        (
                            Purpose::EntrySpecific,
                            Source::NamedGrant {
                                grant: named,
                                object,
                                mode,
                            },
                        ) if ordinal >= 2 => {
                            if named.workspace != owner.workspace
                                || named.deployment != owner.assembler_deployment
                                || mode != shared::kernel_abi::TransferMode::Move
                            {
                                return Err(Error::Body);
                            }
                            let source = checked_named_grant_source(selection, named, object)
                                .ok_or(Error::Body)?;
                            let rights = grant.limits.rights;
                            if (source.kind == shared::kernel_abi::HandleType::Clock
                                && rights != shared::kernel_abi::CLOCK_RIGHT_READ_NOW)
                                || (source.kind == shared::kernel_abi::HandleType::Endpoint
                                    && (rights == 0
                                        || rights
                                            & !(shared::kernel_abi::ENDPOINT_RIGHT_INVOKE
                                                | shared::kernel_abi::ENDPOINT_RIGHT_SEND)
                                            != 0))
                            {
                                return Err(Error::Body);
                            }
                            initial_extras.push(
                                shared::namespace::InitialHandleSpec::new(
                                    slot.target_slot,
                                    slot.kind,
                                    rights,
                                )
                                .and_then(|spec| {
                                    spec.with_operation_budget(grant.limits.operation_budget)
                                })
                                .ok_or(Error::Body)?,
                            );
                            named_grants.push((slot.target_slot, source));
                        }
                        (
                            Purpose::ServiceProvider,
                            Source::ServiceProvider { provided_interface },
                        ) => {
                            let slot_ref =
                                package_native_core::native_capability_bindings::SlotRef {
                                    instance,
                                    target_slot: slot.target_slot,
                                };
                            let resolved = deployment
                                .capabilities()
                                .providers()
                                .iter()
                                .find(|provider| provider.slot == slot_ref)
                                .ok_or(Error::Body)?;
                            let interface = slot.interface.ok_or(Error::Body)?;
                            if resolved.provided_interface != provided_interface
                                || grant.limits.rights == 0
                                || grant.limits.rights
                                    & !(shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE
                                        | shared::kernel_abi::ENDPOINT_RIGHT_WAIT_RECEIVE)
                                    != 0
                                || slot.kind != shared::kernel_abi::HandleType::Endpoint
                            {
                                return Err(Error::Body);
                            }
                            // The original creator retains the provider's local client. Runtime
                            // User callers receive copies from that real owner, not static rows.
                            let mut client_rights = shared::kernel_abi::ENDPOINT_RIGHT_INVOKE;
                            for client in &resolved.clients {
                                let client_initial = deployment
                                    .capabilities()
                                    .instances()
                                    .get(usize::from(client.instance))
                                    .ok_or(Error::Body)?
                                    .initial();
                                let choice = client_initial
                                    .choices()
                                    .iter()
                                    .find(|choice| choice.target_slot == client.target_slot)
                                    .ok_or(Error::Body)?;
                                let client_grant = choice.grant.ok_or(Error::Body)?;
                                if !matches!(client_grant.source, Source::ServiceClient { .. })
                                    || client_grant.limits.rights == 0
                                    || client_grant.limits.rights
                                        & !(shared::kernel_abi::ENDPOINT_RIGHT_INVOKE
                                            | shared::kernel_abi::ENDPOINT_RIGHT_SEND)
                                        != 0
                                {
                                    return Err(Error::Body);
                                }
                                client_rights |= client_grant.limits.rights;
                            }
                            providers.push(CollectedProvider {
                                target_slot: slot.target_slot,
                                interface_id: interface.interface_id,
                                interface_revision: interface.interface_revision,
                                contract_digest: interface.contract_digest,
                                effective: resolved.effective.clone(),
                                clients: resolved.clients.clone(),
                                client_rights,
                            });
                            initial_extras.push(
                                shared::namespace::InitialHandleSpec::new(
                                    slot.target_slot,
                                    shared::kernel_abi::HandleType::Endpoint,
                                    grant.limits.rights,
                                )
                                .and_then(|spec| {
                                    spec.with_operation_budget(grant.limits.operation_budget)
                                })
                                .ok_or(Error::Body)?,
                            );
                        }
                        (Purpose::ServiceClient, Source::ServiceClient { .. }) => {
                            let client = package_native_core::native_capability_bindings::SlotRef {
                                instance,
                                target_slot: slot.target_slot,
                            };
                            let provider = deployment
                                .capabilities()
                                .providers()
                                .iter()
                                .find(|provider| provider.clients.contains(&client))
                                .ok_or(Error::Body)?;
                            if grant.limits.rights == 0
                                || grant.limits.rights
                                    & !(shared::kernel_abi::ENDPOINT_RIGHT_INVOKE
                                        | shared::kernel_abi::ENDPOINT_RIGHT_SEND)
                                    != 0
                                || slot.kind != shared::kernel_abi::HandleType::Endpoint
                            {
                                return Err(Error::Body);
                            }
                            service_clients.push(CollectedServiceClient {
                                target_slot: slot.target_slot,
                                provider_instance: provider.slot.instance,
                                provider_slot: provider.slot.target_slot,
                            });
                            initial_extras.push(
                                shared::namespace::InitialHandleSpec::new(
                                    slot.target_slot,
                                    shared::kernel_abi::HandleType::Endpoint,
                                    grant.limits.rights,
                                )
                                .and_then(|spec| {
                                    spec.with_operation_budget(grant.limits.operation_budget)
                                })
                                .ok_or(Error::Body)?,
                            );
                        }
                        _ => return Err(Error::Body),
                    }
                }
                let process_self_slot = process_self_slot.ok_or(Error::Body)?;
                let namespace_slot = namespace_slot.ok_or(Error::Body)?;
                let namespace = crate::assembler_namespace::NamespaceContentView::from_checked(
                    namespaces[index]
                        .readonly_content_profile()
                        .map_err(|_| Error::Body)?,
                    &package_nodes,
                )
                .map_err(|_| Error::Body)?;

                // Use the exact code closure already consumed by this load-plan checker. Graph
                // ordinals only locate same-checker PackageInputs; they never become runtime names.
                let code = initial.services().code();
                let mut sources = alloc::vec::Vec::new();
                sources
                    .try_reserve_exact(code.members().len())
                    .map_err(|_| Error::Capacity)?;
                for member in code.members() {
                    let package = ordered.get(usize::from(member.node)).ok_or(Error::Body)?;
                    let manifest =
                        shared::package_manifest::PackageManifest::parse(package.manifest)
                            .map_err(|_| Error::Body)?;
                    let object = manifest
                        .object(usize::from(member.object))
                        .ok_or(Error::Body)?;
                    let publication = (0..record.publication_count())
                        .filter_map(|i| record.publication(i))
                        .find(|row| row.revision == member.package_revision)
                        .ok_or(Error::Body)?;
                    let content = shared::sealed_object::ContentBinding {
                        store_id: expected_store,
                        publication,
                        trust_epoch: epoch,
                        object_index: u64::from(member.object),
                        kind: object.kind,
                        object_hash: member.object_hash,
                        byte_length: object.byte_length,
                        maximum_permissions: shared::sealed_object::PERMISSION_READ_EXECUTE,
                    };
                    content.validate().map_err(|_| Error::Body)?;
                    sources.push(content);
                }
                complete_publication_sources(record, &ordered, epoch, &mut sources)?;
                Ok(CollectedLaunch {
                    instance,
                    limits: deployment.instances()[index],
                    projection: plan.projection(),
                    sources,
                    startup_contract,
                    environment_keys,
                    environment_maximum,
                    process_self_slot,
                    process_self_rights,
                    namespace_slot,
                    namespace_rights,
                    initial_extras,
                    named_grants,
                    providers,
                    service_clients,
                    namespace,
                })
            };
            let launch = build_launch(&plan, action.instance)?;
            let actions: alloc::vec::Vec<CollectedAction> = deployment
                .actions()
                .iter()
                .filter(|action| {
                    deployment.capabilities().instances()[usize::from(action.instance)]
                        .initial()
                        .deployment()
                        .workspace
                        == owner.workspace
                })
                .map(|action| CollectedAction {
                    name: alloc::string::String::from(action.name),
                    realm: deployment.capabilities().instances()[usize::from(action.instance)]
                        .initial()
                        .deployment()
                        .realm,
                    instance: action.instance,
                })
                .collect();
            let correspondence = deployment.correspondence_projection();
            let mut others = alloc::vec::Vec::new();
            if collect_other_launches {
                others
                    .try_reserve_exact(actions.len())
                    .map_err(|_| Error::Capacity)?;
                for other in &actions {
                    if other.instance == action.instance
                        || others
                            .iter()
                            .any(|launch: &CollectedLaunch| launch.instance == other.instance)
                    {
                        continue;
                    }
                    let other_target = shared::native_action::NativeTargetReference {
                        assembly_object_id: record.raw_object_id(),
                        action: shared::native_action::NativeActionReference {
                            source_object_id: selection.action().source_object_id,
                            realm: other.realm,
                            name: &other.name,
                        },
                    };
                    let other_plan = NativeLoadPlan::check_target_reference(
                        deployment,
                        owner,
                        expected_store,
                        record,
                        bytes,
                        other_target,
                    )
                    .map_err(|_| Error::Body)?;
                    others.push(build_launch(&other_plan, other.instance)?);
                }
            }
            let consumed = consume(&plan, launch, others)?;
            Ok((correspondence, actions, consumed))
        })
        .map_err(|_| Error::Body)?
}

/// Complete the original checked code roster with publication coverage read as bytes. This is
/// private content selection, not a proof or authority: Entry must acquire, observe and read
/// every resulting actual Source through the same original Package request path.
#[cfg(any(feature = "package-verification", test))]
fn complete_publication_sources(
    record: shared::native_assembly::NativeAssemblyRecord<'_>,
    packages: &[package_native_core::dependency_bindings::PackageInput<'_>],
    epoch: u64,
    sources: &mut alloc::vec::Vec<shared::sealed_object::ContentBinding>,
) -> Result<(), Error> {
    use shared::{package_manifest::PackageManifest, sealed_object};
    // Code ordering is the original NativeLoadPlan member ordering. Existing code Sources
    // cover their publications; no second reference is acquired for those rows.
    for source in sources.iter() {
        source.validate().map_err(|_| Error::Body)?;
        if source.store_id != record.store_id()
            || source.trust_epoch != epoch
            || source.maximum_permissions != sealed_object::PERMISSION_READ_EXECUTE
            || source.byte_length > shared::memory_service::MM_SOURCE_MAX_BYTES
            || !(0..record.publication_count())
                .any(|i| record.publication(i) == Some(source.publication))
        {
            return Err(Error::Body);
        }
    }
    let missing = (0..record.publication_count())
        .filter(|&i| {
            !sources
                .iter()
                .any(|source| Some(source.publication) == record.publication(i))
        })
        .count();
    sources
        .try_reserve_exact(missing)
        .map_err(|_| Error::Capacity)?;
    // Record rows are canonical by full revision, independently of source/catalog ordinals.
    for index in 0..record.publication_count() {
        let publication = record.publication(index).ok_or(Error::Body)?;
        if sources
            .iter()
            .any(|source| source.publication == publication)
        {
            continue;
        }
        let mut selected = None;
        for package in packages {
            let manifest = PackageManifest::parse(package.manifest).map_err(|_| Error::Body)?;
            if manifest.revision_digest() != publication.revision {
                continue;
            }
            // Only the already checked complete manifest supplies the ordinal and object.
            // Empty or oversized objects cannot be manufactured into Source coverage.
            selected = (0..manifest.counts()[0]).find_map(|ordinal| {
                let object = manifest.object(ordinal)?;
                (1..=shared::memory_service::MM_SOURCE_MAX_BYTES)
                    .contains(&object.byte_length)
                    .then_some((ordinal, object))
            });
            break;
        }
        let (ordinal, object) = selected.ok_or(Error::Body)?;
        let source = sealed_object::ContentBinding {
            store_id: record.store_id(),
            publication,
            trust_epoch: epoch,
            object_index: ordinal as u64,
            kind: object.kind,
            object_hash: object.hash,
            byte_length: object.byte_length,
            // Preserve the actual Package producer's immutable ceiling. A publication-only
            // Source is read for coverage and never becomes a mapping/code member because
            // its ceiling permits execution; only the independently checked LoadPlan does.
            maximum_permissions: if object.kind == shared::package_manifest::ObjectKind::NativeElf {
                sealed_object::PERMISSION_READ_EXECUTE
            } else {
                sealed_object::PERMISSION_READ
            },
        };
        source.validate().map_err(|_| Error::Body)?;
        sources.push(source);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn check_package_inputs_into(
    inputs: PackageBootProvisioning<'_>,
    process_self: RawHandle,
    clock: RawHandle,
    package_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *mut u8,
    request_ticks: u64,
    destination: &mut [u8],
    sink: &mut impl InputSink,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), Error> {
    let expected = inputs.binding();
    let trusted_keys = inputs.trusted_keys().map_err(|_| Error::Body)?;
    let trusted_keys = &trusted_keys[..inputs.key_count()];
    use shared::{package_record::PackageRecord, system_boot::*};
    if destination.len() < shared::package_record::MAX_BYTES
        || owner_page.is_null()
        || owner_page as usize % PAGE_BYTES != 0
        || request_ticks == 0
    {
        return Err(Error::Body);
    }
    // One end and one actual call counter cover Describe, catalog, records and all components.
    // A short successful copy cannot obtain an unbounded sequence of fresh call windows.
    let end = boot_invocation::deadline(clock, request_ticks, execute).map_err(Error::Kernel)?;
    sink.begin(end, destination)?;
    let mut remaining = ASSEMBLER_PACKAGE_INPUT_MAX_CALLS;
    let mut query = |request: receipt::Request| {
        if remaining == 0 {
            return Err(Error::Capacity);
        }
        let now = execute(
            TrapCall::clock_now(clock).map_err(|s| Error::Kernel(KernelCallError::Kernel(s)))?,
        )
        .and_then(runtime_native::trap::BootMonotonicInstant::from_call_success)
        .map_err(Error::Kernel)?;
        if now.clock_epoch() != end.clock_epoch {
            return Err(Error::Kernel(KernelCallError::Kernel(
                KernelStatus::ClockEpochMismatch,
            )));
        }
        if now.ticks() >= end.ticks {
            return Err(Error::Kernel(KernelCallError::Kernel(
                KernelStatus::DeadlineExceeded,
            )));
        }
        remaining -= 1;
        let reply = unsafe {
            invoke_with_deadline(
                request,
                process_self,
                clock,
                package_endpoint,
                owner_page,
                request_ticks,
                end,
                execute,
            )
        }?;
        if reply.status() != receipt::Status::Success {
            return Err(Error::Provider(reply.status()));
        }
        Ok(reply)
    };
    let describe = receipt::Request::DescribeCatalog {
        buffer_offset: 0,
        buffer,
    };
    let reply = query(describe)?;
    let copied = describe.success_copy_bytes(reply) as usize;
    // Only a terminal delivery restored this window; every owner borrow ends before query().
    let observation = Observation::parse(expected, unsafe {
        core::slice::from_raw_parts(owner_page, copied)
    })
    .map_err(Error::Protocol)?;
    let length = expected.byte_length() as usize;
    let mut offset = 0;
    while offset < length {
        let requested_bytes = core::cmp::min(WINDOW_BYTES, length - offset) as u64;
        let reply = query(receipt::Request::ReadCatalogRange {
            catalog_offset: offset as u64,
            requested_bytes,
            buffer_offset: 0,
            buffer,
        })?;
        let copied = check_range_reply(reply, length as u64, offset as u64, requested_bytes)?;
        destination[offset..offset + copied]
            .copy_from_slice(unsafe { core::slice::from_raw_parts(owner_page, copied) });
        offset += copied;
    }
    let catalog = expected
        .check_catalog(expected.store_id(), &destination[..length])
        .map_err(|_| Error::Protocol(receipt::Error::Binding))?;
    if usize::from(observation.action_count) != catalog.action_count()
        || usize::from(observation.node_count) != catalog.forest().node_count()
        || (0..catalog.forest().node_count()).any(|i| {
            catalog.forest().node(i).map(|n| n.revision()) != Some(observation.nodes[i].revision)
        })
    {
        return Err(Error::Protocol(receipt::Error::Binding));
    }
    sink.catalog(
        &destination[..length],
        &observation.nodes[..usize::from(observation.node_count)],
    )?;
    for publication in observation
        .nodes
        .iter()
        .take(usize::from(observation.node_count))
    {
        let mut offset = 0;
        let mut record_length = None;
        loop {
            let requested_bytes =
                core::cmp::min(WINDOW_BYTES, shared::package_record::MAX_BYTES - offset) as u64;
            let reply = query(receipt::Request::ReadRecordRange {
                revision: publication.revision,
                record_offset: offset as u64,
                requested_bytes,
                buffer_offset: 0,
                buffer,
            })?;
            let total = reply.inline_words()[0];
            if record_length.is_some_and(|length| length != total)
                || total > shared::package_record::MAX_BYTES as u64
            {
                return Err(Error::Body);
            }
            record_length = Some(total);
            let copied = check_range_reply(reply, total, offset as u64, requested_bytes)?;
            destination[offset..offset + copied]
                .copy_from_slice(unsafe { core::slice::from_raw_parts(owner_page, copied) });
            offset += copied;
            if offset as u64 == total {
                break;
            }
        }
        if shared::raw_store::raw_store_object_id(&destination[..offset])
            != publication.winner_record_id
        {
            return Err(Error::Body);
        }
        let record = PackageRecord::parse(&destination[..offset]).map_err(|_| Error::Body)?;
        if record.manifest().revision_digest() != publication.revision {
            return Err(Error::Body);
        }
        let proof = record.provenance_mapping();
        let attestation_count = record.attestation_count() as usize;
        let mut aggregate = proof.byte_length();
        if aggregate > PACKAGE_CONTENT_QUERY_MAX_PROVENANCE_BYTES {
            return Err(Error::Capacity);
        }
        for index in 0..record.manifest().counts()[0] {
            aggregate = aggregate
                .checked_add(
                    record
                        .manifest()
                        .object(index)
                        .ok_or(Error::Body)?
                        .byte_length,
                )
                .ok_or(Error::Capacity)?;
        }
        if aggregate > PACKAGE_CONTENT_QUERY_MAX_CLOSURE_BYTES {
            return Err(Error::Capacity);
        }
        // A retaining sink allocates all object destinations here, while only private
        // record scratch is borrowed. The later transferred-window copy cannot allocate.
        sink.package(&record)?;
        for index in 0..record.manifest().counts()[0] {
            let object = record.manifest().object(index).ok_or(Error::Body)?;
            unsafe {
                read_component_with(
                    object.byte_length,
                    object.hash,
                    owner_page,
                    &mut |offset, requested_bytes| receipt::Request::ReadContentRange {
                        revision: publication.revision,
                        object_index: index as u64,
                        content_offset: offset,
                        requested_bytes,
                        buffer_offset: 0,
                        buffer,
                    },
                    &mut query,
                    &mut |offset, bytes| sink.content(index, offset as usize, bytes),
                )
            }?;
        }
        // No record/manifest borrow survives this point. Reuse the original private scratch
        // for the complete bounded provenance blob, including arbitrarily short range copies.
        let length = proof.byte_length() as usize;
        unsafe {
            read_component_with(
                proof.byte_length(),
                proof.object_hash(),
                owner_page,
                &mut |offset, requested_bytes| receipt::Request::ReadProvenanceRange {
                    revision: publication.revision,
                    provenance_offset: offset,
                    requested_bytes,
                    buffer_offset: 0,
                    buffer,
                },
                &mut query,
                &mut |offset, bytes| {
                    destination[offset as usize..offset as usize + bytes.len()]
                        .copy_from_slice(bytes);
                    Ok(())
                },
            )
        }?;
        let attestations = &destination[..length];
        let slot_bytes = shared::build_provenance::BUILD_PROVENANCE_BYTES;
        if attestations.len() != attestation_count * slot_bytes {
            return Err(Error::Body);
        }
        let mut previous: Option<&[u8]> = None;
        for slot in attestations.chunks_exact(slot_bytes) {
            if previous.is_some_and(|prior| prior >= slot) {
                return Err(Error::Body);
            }
            shared::build_provenance::verify_build_provenance_attestation(
                slot,
                publication.revision,
                inputs.trust_policy_epoch(),
                trusted_keys,
            )
            .map_err(Error::Provenance)?;
            previous = Some(slot);
        }
        sink.provenance(attestations)?;
    }
    sink.finish(inputs)?;
    // Even the final successful terminal must fit the original outer budget.
    let now =
        execute(TrapCall::clock_now(clock).map_err(|s| Error::Kernel(KernelCallError::Kernel(s)))?)
            .and_then(runtime_native::trap::BootMonotonicInstant::from_call_success)
            .map_err(Error::Kernel)?;
    if now.clock_epoch() != end.clock_epoch || now.ticks() >= end.ticks {
        return Err(Error::Kernel(KernelCallError::Kernel(
            if now.clock_epoch() != end.clock_epoch {
                KernelStatus::ClockEpochMismatch
            } else {
                KernelStatus::DeadlineExceeded
            },
        )));
    }
    Ok(())
}

// Query returns only after the original terminal/Close restored custody. A bounded borrow
// of the window ends before the next request; copies never retain a window reference.
unsafe fn read_component_with(
    total: u64,
    expected_hash: [u8; 32],
    owner_page: *const u8,
    request: &mut impl FnMut(u64, u64) -> receipt::Request,
    query: &mut impl FnMut(receipt::Request) -> Result<receipt::Reply, Error>,
    accept: &mut impl FnMut(u64, &[u8]) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut hash = blake3::Hasher::new();
    hash.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
    hash.update(&total.to_le_bytes());
    let mut offset = 0;
    while offset < total {
        let requested_bytes = core::cmp::min(WINDOW_BYTES as u64, total - offset);
        let reply = query(request(offset, requested_bytes))?;
        let copied = check_range_reply(reply, total, offset, requested_bytes)?;
        let bytes = unsafe { core::slice::from_raw_parts(owner_page, copied) };
        hash.update(bytes);
        accept(offset, bytes)?;
        offset += copied as u64;
    }
    if hash.finalize().as_bytes() != &expected_hash {
        return Err(Error::Body);
    }
    Ok(())
}

fn check_range_reply(
    reply: receipt::Reply,
    total: u64,
    offset: u64,
    requested: u64,
) -> Result<usize, Error> {
    let [observed, copied] = reply.inline_words();
    if observed != total
        || copied == 0
        || copied > requested
        || offset.checked_add(copied).is_none_or(|end| end > total)
    {
        return Err(Error::Body);
    }
    Ok(copied as usize)
}

unsafe fn invoke(
    request: receipt::Request,
    process_self: RawHandle,
    clock: RawHandle,
    package_endpoint: RawHandle,
    owner_page: *mut u8,
    request_ticks: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<receipt::Reply, Error> {
    let end = boot_invocation::deadline(clock, request_ticks, execute).map_err(Error::Kernel)?;
    unsafe {
        invoke_with_deadline(
            request,
            process_self,
            clock,
            package_endpoint,
            owner_page,
            request_ticks,
            end,
            execute,
        )
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn invoke_with_deadline(
    request: receipt::Request,
    process_self: RawHandle,
    clock: RawHandle,
    package_endpoint: RawHandle,
    owner_page: *mut u8,
    request_ticks: u64,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<receipt::Reply, Error> {
    let mut descriptor = [0; receipt::MAX_DESCRIPTOR_BYTES];
    let length = request
        .encode_descriptor(end, &mut descriptor)
        .map_err(Error::Protocol)?;
    loop {
        let snapshot = unsafe {
            snapshot(
                process_self,
                &descriptor[..length],
                owner_page,
                end,
                execute,
            )
        }
        .map_err(Error::Kernel)?;
        let start = TrapCall::endpoint_invoke_start(
            package_endpoint,
            request.operation(),
            0,
            [0; 2],
            snapshot.handle(),
            u8::from(request.buffer() != RawHandle::INVALID),
            end,
        )
        .map_err(KernelCallError::Kernel)
        .and_then(&mut *execute)
        .and_then(InvocationStartResult::from_call_success)
        .map(|started| started.invocation());
        let snapshot_close = close_snapshot(snapshot, execute);
        if matches!(
            start,
            Err(KernelCallError::Kernel(
                KernelStatus::WouldBlock | KernelStatus::ResourceExhausted
            ))
        ) && snapshot_close.is_ok()
        {
            // No Invocation was accepted and descriptor custody is closed. A full Endpoint
            // queue reports ResourceExhausted; wait under the original end for admission.
            let now = execute(
                TrapCall::clock_now(clock)
                    .map_err(|status| Error::Kernel(KernelCallError::Kernel(status)))?,
            )
            .and_then(runtime_native::trap::BootMonotonicInstant::from_call_success)
            .map_err(Error::Kernel)?;
            if now.clock_epoch() != end.clock_epoch || now.ticks() >= end.ticks {
                return Err(Error::Kernel(KernelCallError::Kernel(
                    if now.clock_epoch() != end.clock_epoch {
                        KernelStatus::ClockEpochMismatch
                    } else {
                        KernelStatus::DeadlineExceeded
                    },
                )));
            }
            let mut wake = now
                .checked_add_ticks(shared::system_boot::ASSEMBLER_IDLE_SLEEP_TICKS)
                .ok_or(Error::Kernel(KernelCallError::Kernel(
                    KernelStatus::ResourceExhausted,
                )))?;
            wake.ticks = wake.ticks.min(end.ticks);
            let sleep = TrapCall::sleep_until(wake)
                .map_err(|status| Error::Kernel(KernelCallError::Kernel(status)))?;
            match execute(sleep).and_then(KernelCallSuccess::expect_empty) {
                Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)) => continue,
                Ok(()) => return Err(Error::Kernel(KernelCallError::NonCanonicalSuccess)),
                Err(error) => return Err(Error::Kernel(error)),
            }
        }
        let envelope = finish(start, snapshot_close, clock, request_ticks, end, execute)
            .map_err(Error::Kernel)?;
        return receipt::Reply::decode(request, envelope).map_err(Error::Protocol);
    }
}

unsafe fn snapshot(
    process_self: RawHandle,
    bytes: &[u8],
    owner_page: *mut u8,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<ControlBufferSnapshot, KernelCallError> {
    if bytes.is_empty() || bytes.len() as u64 > PROCESS_CONTROL_BUFFER_MAX_BYTES {
        return Err(KernelCallError::Kernel(KernelStatus::InvalidDescriptor));
    }
    // SAFETY: the exact Ordinary owner page is caller-owned with no invocation outstanding.
    // Only the encoded public descriptor enters it; it is erased before Endpoint Start.
    let page = unsafe { core::slice::from_raw_parts_mut(owner_page, WINDOW_BYTES) };
    page[..bytes.len()].copy_from_slice(bytes);
    let result =
        TrapCall::snapshot_control_buffer(process_self, owner_page as u64, bytes.len() as u64, end)
            .map_err(KernelCallError::Kernel)
            .and_then(execute)
            .and_then(|result| {
                ControlBufferSnapshot::from_call_success(result, bytes.len() as u64)
            });
    page.fill(0);
    result
}

fn close_snapshot(
    snapshot: ControlBufferSnapshot,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    TrapCall::close_control_buffer(snapshot.handle())
        .map_err(KernelCallError::Kernel)
        .and_then(execute)
        .and_then(KernelCallSuccess::expect_empty)
}

fn finish(
    start: Result<RawHandle, KernelCallError>,
    snapshot_close: Result<(), KernelCallError>,
    clock: RawHandle,
    grace_ticks: u64,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<InvocationResultEnvelope, KernelCallError> {
    let invocation = match (start, snapshot_close) {
        (Ok(invocation), _) => invocation,
        (Err(error), Ok(())) => return Err(error),
        (Err(_), Err(_)) => return Err(KernelCallError::NonCanonicalSuccess),
    };
    let result = boot_invocation::take_terminal(invocation, end, clock, grace_ticks, execute);
    let close = TrapCall::close_invocation(invocation)
        .map_err(KernelCallError::Kernel)
        .and_then(execute)
        .and_then(KernelCallSuccess::expect_empty);
    if snapshot_close.is_err() || close.is_err() {
        return Err(KernelCallError::NonCanonicalSuccess);
    }
    result
}

#[cfg(test)]
#[path = "assembler_catalog_tests.rs"]
pub(crate) mod tests;
