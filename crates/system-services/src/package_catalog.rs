//! Bind a machine CatalogBinding to independently observed revision Refs and encode the catalog
//! receipt. This does not load package records, current trust, grant assembler admission or Ready.
//! Publication facts are the live revision Ref, winner record ID and Ref sequence. The service
//! journal recovers Promote history only; an empty journal cannot negate an offline catalog.

use shared::bootstrap_catalog::{Catalog, CatalogBinding};
use shared::dependency_forest::MAX_NODES;
use shared::kernel_abi::{
    ProcessBootContextObservation, ReceivedInvocationEnvelope, ReceivedIssuerKind,
    ReceivedSubjectKind,
};
use shared::package_catalog_service::{self as receipt, NodePublication, Observation};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Catalog(shared::bootstrap_catalog::Error),
    Unpublished,
    Observation(receipt::Error),
    InvalidCallerPolicy,
    NotAuthorized,
    Protocol(receipt::Error),
}

/// Catalog bytes that match the independent machine expectation and whose every forest
/// node revision has an independently observed revision Ref.
pub struct VerifiedCatalog<'a> {
    catalog: Catalog<'a>,
    nodes: [NodePublication; MAX_NODES],
}

impl<'a> VerifiedCatalog<'a> {
    pub fn catalog(&self) -> &Catalog<'a> {
        &self.catalog
    }

    pub fn commitment(&self) -> [u8; 32] {
        self.catalog.commitment()
    }

    /// One entry per catalog forest node, in forest order; the count is the parsed forest's
    /// node count. Each entry is the revision Ref observation that binding proved, not a record
    /// read: the winner record bytes are a separate source.
    pub fn publications(&self) -> &[NodePublication] {
        &self.nodes[..self.catalog.forest().node_count()]
    }
}

/// `expected` is a machine provisioning input, never derived from `bytes`.
/// `observed_store` is the authenticated raw session store, not a payload field.
/// `observed_revision` returns the independently observed winner record ID and Ref sequence
/// for that exact PackageRevision. Absence is Unpublished; this lookup is not a journal.
pub fn verify_published_catalog<'a>(
    expected: CatalogBinding,
    observed_store: [u8; 32],
    bytes: &'a [u8],
    mut observed_revision: impl FnMut([u8; 32]) -> Option<([u8; 32], u64)>,
) -> Result<VerifiedCatalog<'a>, Error> {
    let catalog = expected
        .check_catalog(observed_store, bytes)
        .map_err(Error::Catalog)?;
    let forest = catalog.forest();
    if forest.node_count() == 0 || forest.node_count() > MAX_NODES {
        return Err(Error::Unpublished);
    }
    let mut nodes = [NodePublication {
        revision: [0; 32],
        winner_record_id: [0; 32],
        ref_sequence: 0,
    }; MAX_NODES];
    for index in 0..forest.node_count() {
        let revision = forest.node(index).expect("parsed node").revision();
        let Some((winner_record_id, ref_sequence)) = observed_revision(revision) else {
            return Err(Error::Unpublished);
        };
        if winner_record_id == [0; 32] || ref_sequence == 0 || ref_sequence == u64::MAX {
            return Err(Error::Unpublished);
        }
        nodes[index] = NodePublication {
            revision,
            winner_record_id,
            ref_sequence,
        };
    }
    Ok(VerifiedCatalog { catalog, nodes })
}

/// Encode the catalog receipt. `expected` is the same independent machine input used to
/// verify; the observation never derives it from `verified` bytes.
pub fn encode_catalog_observation(
    expected: CatalogBinding,
    verified: &VerifiedCatalog<'_>,
    output: &mut [u8],
) -> Result<usize, Error> {
    let catalog = verified.catalog();
    let forest = catalog.forest();
    let node_count = u16::try_from(forest.node_count()).map_err(|_| Error::Unpublished)?;
    if forest.node_count() > MAX_NODES || node_count == 0 {
        return Err(Error::Unpublished);
    }
    if catalog.raw_object_id() != expected.object_id()
        || catalog.commitment() != expected.commitment()
        || catalog.as_bytes().len() as u64 != expected.byte_length()
    {
        return Err(Error::Observation(receipt::Error::Binding));
    }
    let observation = Observation {
        store_id: expected.store_id(),
        object_id: expected.object_id(),
        commitment: expected.commitment(),
        byte_length: expected.byte_length(),
        action_count: u16::try_from(catalog.action_count()).map_err(|_| Error::Unpublished)?,
        node_count,
        nodes: verified.nodes,
    };
    observation.encode(output).map_err(Error::Observation)
}

/// Provider-local binding of live ProcessSelf and the machine-selected local/peer assembler.
/// Construct it from the boot projection and checked profile, never from a request payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallerPolicy {
    own_context: ProcessBootContextObservation,
    assembler_role: u64,
    normal_assembler: Option<(u64, u64)>,
}

impl CallerPolicy {
    pub fn new(
        own_context: ProcessBootContextObservation,
        assembler_role: u64,
    ) -> Result<Self, Error> {
        if assembler_role == 0 || assembler_role == own_context.root_role() {
            return Err(Error::InvalidCallerPolicy);
        }
        Ok(Self {
            own_context,
            assembler_role,
            normal_assembler: None,
        })
    }

    /// The same checked M1 profile is compiled into this provider and reconciled with both
    /// workspace rosters. The kernel authenticates the peer generation before Receive.
    pub fn new_m1(
        own_context: ProcessBootContextObservation,
        profile: shared::boot_policy::M1RawStoreRootBuildProfile,
    ) -> Result<Self, Error> {
        use shared::boot_policy::M1RawStoreCaller;
        let package = profile.boot_binding(M1RawStoreCaller::SystemPackage).unwrap();
        let assembler = profile.boot_binding(M1RawStoreCaller::SystemAssembler).unwrap();
        if own_context.root_role() != package.root_role_id
            || own_context.system_workspace() == profile.normal_workspace_id()
        {
            return Err(Error::InvalidCallerPolicy);
        }
        let mut policy = Self::new(own_context, assembler.root_role_id)?;
        policy.normal_assembler = Some((profile.normal_workspace_id(), profile.normal_assembler_role_id()));
        Ok(policy)
    }

    /// The adapter calls this on the envelope just copied by Receive on its exact initial provider
    /// handle, before looking up catalog bytes or interpreting the attached Buffer.
    pub fn authorize(
        self,
        envelope: ReceivedInvocationEnvelope,
    ) -> Result<receipt::Request, Error> {
        if !envelope.is_well_formed() {
            return Err(Error::Protocol(receipt::Error::Shape));
        }
        let caller = envelope.origin;
        let local = caller.subject_primary == self.own_context.boot_generation()
            && caller.issuer_revision == self.own_context.boot_generation()
            && caller.workspace_id == self.own_context.system_workspace()
            && caller.subject_role == self.assembler_role;
        let peer = self.normal_assembler.is_some_and(|(workspace, role)| {
            caller.workspace_id == workspace && caller.subject_role == role
                && matches!(envelope.operation,
                    receipt::DESCRIBE_CATALOG | receipt::READ_CATALOG_RANGE
                    | receipt::READ_RECORD_RANGE | receipt::READ_CONTENT_RANGE
                    | receipt::READ_PROVENANCE_RANGE)
        });
        if envelope.delegated
            || !envelope.expects_reply
            || caller != envelope.current_sender
            || caller.subject_kind != ReceivedSubjectKind::BootRoot
            || caller.issuer_kind != ReceivedIssuerKind::BootServiceSet
            || !(local || peer)
        {
            return Err(Error::NotAuthorized);
        }
        receipt::Request::decode(envelope).map_err(Error::Protocol)
    }
}

/// Authorize the current direct assembler before touching catalog bytes or output. Runtime must
/// still obtain the envelope through its live initial Endpoint and validate deadline/Buffer custody.
/// `catalog = None` means this provider has not yet bound an independent machine CatalogBinding;
/// that is Unavailable, not Success and not a missing object.
pub fn reply_to_received_request(
    policy: CallerPolicy,
    envelope: ReceivedInvocationEnvelope,
    catalog: Option<(CatalogBinding, &VerifiedCatalog<'_>)>,
    output: &mut [u8],
) -> Result<receipt::Reply, Error> {
    let request = policy.authorize(envelope)?;
    let Some((expected, verified)) = catalog else {
        return receipt::Reply::new(request, receipt::Status::Unavailable, [0, 0])
            .map_err(Error::Protocol);
    };
    match request {
        receipt::Request::DescribeCatalog { .. } => {
            match encode_catalog_observation(expected, verified, output) {
                Ok(bytes) => {
                    receipt::Reply::new(request, receipt::Status::Success, [bytes as u64, 0])
                        .map_err(Error::Protocol)
                }
                Err(Error::Observation(error)) => Err(Error::Protocol(error)),
                Err(_) => receipt::Reply::new(request, receipt::Status::Unavailable, [0, 0])
                    .map_err(Error::Protocol),
            }
        }
        receipt::Request::ReadCatalogRange {
            catalog_offset,
            requested_bytes,
            ..
        } => {
            let bytes = verified.catalog().as_bytes();
            if bytes.len() as u64 != expected.byte_length() {
                return receipt::Reply::new(request, receipt::Status::Unavailable, [0, 0])
                    .map_err(Error::Protocol);
            }
            if catalog_offset >= expected.byte_length() {
                return receipt::Reply::new(request, receipt::Status::InvalidRequest, [0, 0])
                    .map_err(Error::Protocol);
            }
            let copied =
                core::cmp::min(requested_bytes, expected.byte_length() - catalog_offset) as usize;
            let start = catalog_offset as usize;
            let chunk = bytes
                .get(start..start + copied)
                .ok_or(Error::Protocol(receipt::Error::Output))?;
            output
                .get_mut(..copied)
                .ok_or(Error::Protocol(receipt::Error::Output))?
                .copy_from_slice(chunk);
            receipt::Reply::new(
                request,
                receipt::Status::Success,
                [expected.byte_length(), copied as u64],
            )
            .map_err(Error::Protocol)
        }
        // Component bytes require the live Package Raw/current-trust path in package_runtime.
        // The pure catalog receipt owner cannot manufacture that source.
        receipt::Request::ReadRecordRange { .. }
        | receipt::Request::ReadContentRange { .. }
        | receipt::Request::ReadProvenanceRange { .. }
        | receipt::Request::AcquireSource { .. } => {
            receipt::Reply::new(request, receipt::Status::Unavailable, [0, 0])
                .map_err(Error::Protocol)
        }
    }
}

#[cfg(test)]
#[path = "package_catalog_tests.rs"]
pub(crate) mod tests;
