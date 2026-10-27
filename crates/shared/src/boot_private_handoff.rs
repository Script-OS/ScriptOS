//! Canonical private HiveBase↔SoS boot handoff page.
//!
//! This is deliberately a different wire type from the persistent boot-control page.  It is an
//! authority-free codec: parsing and canonical validation do not grant authority, and the value
//! cannot be used as a capability.  With `boot-handoff`, the codec additionally authenticates the
//! page's domain-separated, unkeyed BLAKE3 integrity digest; the trust boundary that decides
//! whether a page may be consumed remains outside this crate.  Digest verification is not caller
//! authentication.

#[cfg(feature = "boot-handoff")]
use constant_time_eq::constant_time_eq_32;

use crate::boot_bundle::M1LocalSourceIdentity;

pub const BOOT_PRIVATE_HANDOFF_MAGIC: [u8; 8] = *b"SOSBHP03";
pub const BOOT_PRIVATE_HANDOFF_VERSION: u16 = 3;
pub const BOOT_PRIVATE_HANDOFF_HEADER_BYTES: usize = 128;
pub const BOOT_PRIVATE_HANDOFF_BODY_BYTES: usize = 480;
pub const BOOT_PRIVATE_HANDOFF_PAGE_BYTES: usize = 4096;
pub const BOOT_PRIVATE_HANDOFF_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootPrivateHandoffPage v3\0";
pub const BOOT_PRIVATE_HANDOFF_RECEIPT_DIGEST_DOMAIN: &[u8] =
    b"ScriptOS BootPrivateHandoffReceipt v3\0";
pub const INVENTORY_BOUND_DIGEST_DOMAIN: &[u8] = b"ScriptOS InventoryBound v3\0";
/// QEMU `virt` C3 private bootstrap mapping profile. These addresses never appear in the page or
/// Native ABI and carry no authority; HiveBase and the SoS bootstrap kernel use them only as one
/// compile-time placement contract for the kernel-only G-stage/VS-stage aperture.
pub const BOOT_PRIVATE_SOURCE_WINDOW_BASE: u64 = 0xC000_0000;
pub const BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES: u64 = 64 * 1024 * 1024;
pub const BOOT_PRIVATE_CONTROL_WINDOW_BASE: u64 = 0xC400_0000;
pub const BOOT_PRIVATE_CONTROL_BACKING_BYTES: u64 = 2 * 1024 * 1024;
/// Kernel-only scratch page used by the resident gateway. It is distinct from the first control
/// page and is never accessible to VU.
pub const BOOT_PRIVATE_CONTROL_SCRATCH_BASE: u64 =
    BOOT_PRIVATE_CONTROL_WINDOW_BASE + BOOT_PRIVATE_HANDOFF_PAGE_BYTES as u64;
pub const BOOT_PRIVATE_CONTROL_SCRATCH_BYTES: u64 = BOOT_PRIVATE_HANDOFF_PAGE_BYTES as u64;
/// Generation-local DMA transport page. It is the third page in the same kernel-only control
/// backing, disjoint from both the handoff mailbox and resident import scratch page. Its address
/// is a machine-profile fact, never a Native ABI field or caller-selected pointer.
pub const BOOT_PRIVATE_DMA_CONTROL_BASE: u64 =
    BOOT_PRIVATE_CONTROL_SCRATCH_BASE + BOOT_PRIVATE_CONTROL_SCRATCH_BYTES;
pub const BOOT_PRIVATE_DMA_CONTROL_BYTES: u64 = BOOT_PRIVATE_HANDOFF_PAGE_BYTES as u64;
/// Paging-enabled SoS virtual addresses for the three transport pages. Their guest-physical
/// backing remains at the control coordinates above. These U=0, RW+NX aliases live in the
/// existing sealed supervisor branch (Sv39 L2 slot 1), outside all kernel placement windows.
/// Bare bootstrap reads the initial handoff at its original guest-physical address.
pub const BOOT_PRIVATE_CONTROL_VIRTUAL_BASE: u64 = 0x7FE0_0000;
pub const BOOT_PRIVATE_SCRATCH_VIRTUAL_BASE: u64 =
    BOOT_PRIVATE_CONTROL_VIRTUAL_BASE + BOOT_PRIVATE_HANDOFF_PAGE_BYTES as u64;
pub const BOOT_PRIVATE_DMA_CONTROL_VIRTUAL_BASE: u64 =
    BOOT_PRIVATE_SCRATCH_VIRTUAL_BASE + BOOT_PRIVATE_CONTROL_SCRATCH_BYTES;
/// First B3 copy transport: local transmit and receive storage in the existing control lease.
/// Each region fits the largest canonical request, including its 64KiB Input copy. These are
/// placement facts, not a queue, a published frame, or authority to consume peer bytes.
#[cfg(feature = "c4-memory-import")]
pub const BOOT_PRIVATE_CHANNEL_FRAME_BYTES: u64 = crate::local_workspace_channel::MAX_REQUEST_BYTES
    .div_ceil(BOOT_PRIVATE_HANDOFF_PAGE_BYTES)
    as u64
    * BOOT_PRIVATE_HANDOFF_PAGE_BYTES as u64;
#[cfg(feature = "c4-memory-import")]
pub const BOOT_PRIVATE_CHANNEL_TX_BASE: u64 =
    BOOT_PRIVATE_DMA_CONTROL_BASE + BOOT_PRIVATE_DMA_CONTROL_BYTES;
#[cfg(feature = "c4-memory-import")]
pub const BOOT_PRIVATE_CHANNEL_RX_BASE: u64 =
    BOOT_PRIVATE_CHANNEL_TX_BASE + BOOT_PRIVATE_CHANNEL_FRAME_BYTES;
#[cfg(feature = "c4-memory-import")]
pub const BOOT_PRIVATE_CHANNEL_TX_VIRTUAL_BASE: u64 = BOOT_PRIVATE_CONTROL_VIRTUAL_BASE
    + BOOT_PRIVATE_CHANNEL_TX_BASE
    - BOOT_PRIVATE_CONTROL_WINDOW_BASE;
#[cfg(feature = "c4-memory-import")]
pub const BOOT_PRIVATE_CHANNEL_RX_VIRTUAL_BASE: u64 = BOOT_PRIVATE_CONTROL_VIRTUAL_BASE
    + BOOT_PRIVATE_CHANNEL_RX_BASE
    - BOOT_PRIVATE_CONTROL_WINDOW_BASE;
/// Exact supervisor alias prefix. Remaining control-extent bytes have no VS mapping.
#[cfg(feature = "c4-memory-import")]
pub const BOOT_PRIVATE_CONTROL_MAPPED_BYTES: u64 = BOOT_PRIVATE_CHANNEL_RX_BASE
    + BOOT_PRIVATE_CHANNEL_FRAME_BYTES
    - BOOT_PRIVATE_CONTROL_WINDOW_BASE;
/// The receive region is read-only at VS stage; HiveBase writes its retained physical backing.
#[cfg(feature = "c4-memory-import")]
pub const BOOT_PRIVATE_CONTROL_WRITABLE_BYTES: u64 =
    BOOT_PRIVATE_CHANNEL_RX_BASE - BOOT_PRIVATE_CONTROL_WINDOW_BASE;
#[cfg(not(feature = "c4-memory-import"))]
pub const BOOT_PRIVATE_CONTROL_MAPPED_BYTES: u64 = BOOT_PRIVATE_DMA_CONTROL_BASE
    + BOOT_PRIVATE_DMA_CONTROL_BYTES
    - BOOT_PRIVATE_CONTROL_WINDOW_BASE;
#[cfg(not(feature = "c4-memory-import"))]
pub const BOOT_PRIVATE_CONTROL_WRITABLE_BYTES: u64 = BOOT_PRIVATE_CONTROL_MAPPED_BYTES;
/// QEMU M1 formal-kernel resident arena. These are machine-profile placement facts rather than
/// Native ABI addresses; HiveBase retains every host-physical address and whole-extent lease
/// behind this guest-physical view.
pub const BOOT_PRIVATE_RESIDENT_ARENA_BASE: u64 =
    BOOT_PRIVATE_CONTROL_WINDOW_BASE + BOOT_PRIVATE_CONTROL_BACKING_BYTES;
#[cfg(not(feature = "c4-memory-import"))]
pub const BOOT_PRIVATE_RESIDENT_ARENA_BYTES: u64 = 4 * 1024 * 1024;
/// C4/M1's arena includes the MM registry, concurrent import transport and the approved
/// Package and Assembler heaps plus Native18 MM's 2MiB BootWired heap. The explicit
/// candidate profile retains the original 16MiB plus one 64MiB KDF workspace, in forty
/// 2MiB extents. Runtime resident metadata follows all 20480 physical slots.
/// This is the physical extent ceiling; the kernel still admits the exact combined live count.
#[cfg(feature = "c4-memory-import")]
pub const BOOT_PRIVATE_RESIDENT_ARENA_BYTES: u64 = (16 + 64) * 1024 * 1024;
pub const BOOT_PRIVATE_RESIDENT_PAGE_BYTES: u64 = 4096;
pub const BOOT_PRIVATE_RESIDENT_PAGE_SLOTS: usize =
    (BOOT_PRIVATE_RESIDENT_ARENA_BYTES / BOOT_PRIVATE_RESIDENT_PAGE_BYTES) as usize;
/// ScriptOS-private VS-kernel→HiveBase extension. It is disjoint from the device gateway and is
/// never a Native ABI or ordinary SBI interface.
pub const BOOT_PRIVATE_HANDOFF_EXTENSION: u64 = 0x5342_4831; // "SBH1"

const _: () = {
    assert!(BOOT_PRIVATE_CONTROL_VIRTUAL_BASE % BOOT_PRIVATE_CONTROL_BACKING_BYTES == 0);
    assert!(BOOT_PRIVATE_CONTROL_VIRTUAL_BASE >> 30 == 1);
    assert!(BOOT_PRIVATE_CONTROL_MAPPED_BYTES <= BOOT_PRIVATE_CONTROL_BACKING_BYTES);
    assert!(BOOT_PRIVATE_CONTROL_WRITABLE_BYTES <= BOOT_PRIVATE_CONTROL_MAPPED_BYTES);
    assert!(BOOT_PRIVATE_CONTROL_MAPPED_BYTES % BOOT_PRIVATE_HANDOFF_PAGE_BYTES as u64 == 0);
    assert!((BOOT_PRIVATE_CONTROL_VIRTUAL_BASE + BOOT_PRIVATE_CONTROL_MAPPED_BYTES - 1) >> 30 == 1);
    assert!((BOOT_PRIVATE_DMA_CONTROL_VIRTUAL_BASE + BOOT_PRIVATE_DMA_CONTROL_BYTES) >> 30 == 1);
    assert!(
        BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES
            == crate::boot_bundle::MAX_BOOT_BUNDLE_BYTES as u64
    );
    assert!(BOOT_PRIVATE_SOURCE_WINDOW_BASE % BOOT_PRIVATE_CONTROL_BACKING_BYTES == 0);
    assert!(BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES % BOOT_PRIVATE_CONTROL_BACKING_BYTES == 0);
    assert!(BOOT_PRIVATE_CONTROL_WINDOW_BASE % BOOT_PRIVATE_CONTROL_BACKING_BYTES == 0);
    assert!(
        BOOT_PRIVATE_SOURCE_WINDOW_BASE + BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES
            == BOOT_PRIVATE_CONTROL_WINDOW_BASE
    );
    assert!(
        BOOT_PRIVATE_CONTROL_SCRATCH_BASE + BOOT_PRIVATE_CONTROL_SCRATCH_BYTES
            == BOOT_PRIVATE_DMA_CONTROL_BASE
    );
    assert!(
        BOOT_PRIVATE_DMA_CONTROL_BASE + BOOT_PRIVATE_DMA_CONTROL_BYTES
            <= BOOT_PRIVATE_CONTROL_WINDOW_BASE + BOOT_PRIVATE_CONTROL_BACKING_BYTES
    );
    assert!(BOOT_PRIVATE_RESIDENT_ARENA_BASE % BOOT_PRIVATE_CONTROL_BACKING_BYTES == 0);
    assert!(BOOT_PRIVATE_RESIDENT_ARENA_BYTES % BOOT_PRIVATE_CONTROL_BACKING_BYTES == 0);
    assert!(BOOT_PRIVATE_RESIDENT_ARENA_BYTES != 0);
};

#[cfg(feature = "c4-memory-import")]
const _: () = {
    assert!(BOOT_PRIVATE_CHANNEL_FRAME_BYTES == 17 * BOOT_PRIVATE_HANDOFF_PAGE_BYTES as u64);
    assert!(BOOT_PRIVATE_CHANNEL_TX_BASE % BOOT_PRIVATE_HANDOFF_PAGE_BYTES as u64 == 0);
    assert!(BOOT_PRIVATE_CHANNEL_RX_BASE % BOOT_PRIVATE_HANDOFF_PAGE_BYTES as u64 == 0);
    assert!(
        BOOT_PRIVATE_CHANNEL_FRAME_BYTES
            >= crate::local_workspace_channel::MAX_REQUEST_BYTES as u64
    );
};

#[repr(u64)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootPrivateHandoffFunction {
    Exchange = 0,
    ResidentExchange = 1,
    WorkspaceMemoryExchange = 2,
    LocalWorkspaceChannelBinding = 3,
    LocalWorkspaceChannelSubmit = 4,
    LocalWorkspaceChannelReceive = 5,
    LocalWorkspaceChannelAcknowledge = 6,
    LocalWorkspaceTerminalSubmit = 7,
    LocalWorkspaceTerminalReceive = 8,
    LocalWorkspaceTerminalAcknowledge = 9,
    UserAdmissionSubmit = 10,
    UserAdmissionReceive = 11,
    UserAdmissionAcknowledge = 12,
    UserAdmissionCommit = 13,
}

impl BootPrivateHandoffFunction {
    pub const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::Exchange),
            1 => Some(Self::ResidentExchange),
            2 if cfg!(feature = "c4-memory-import") => Some(Self::WorkspaceMemoryExchange),
            3 if cfg!(feature = "c4-memory-import") => Some(Self::LocalWorkspaceChannelBinding),
            4 if cfg!(feature = "c4-memory-import") => Some(Self::LocalWorkspaceChannelSubmit),
            5 if cfg!(feature = "c4-memory-import") => Some(Self::LocalWorkspaceChannelReceive),
            6 if cfg!(feature = "c4-memory-import") => Some(Self::LocalWorkspaceChannelAcknowledge),
            7 if cfg!(feature = "c4-memory-import") => Some(Self::LocalWorkspaceTerminalSubmit),
            8 if cfg!(feature = "c4-memory-import") => Some(Self::LocalWorkspaceTerminalReceive),
            9 if cfg!(feature = "c4-memory-import") => Some(Self::LocalWorkspaceTerminalAcknowledge),
            10 if cfg!(feature = "c4-memory-import") => Some(Self::UserAdmissionSubmit),
            11 if cfg!(feature = "c4-memory-import") => Some(Self::UserAdmissionReceive),
            12 if cfg!(feature = "c4-memory-import") => Some(Self::UserAdmissionAcknowledge),
            13 if cfg!(feature = "c4-memory-import") => Some(Self::UserAdmissionCommit),
            _ => None,
        }
    }

    pub const fn raw(self) -> u64 {
        self as u64
    }
}

/// Canonical cross-layer facts committed by `Discovered -> Bound`.
///
/// This value carries no authority. HiveBase may mint an authoritative receipt only from its
/// inventory/source owners, and SoS must additionally authenticate the private mapping and trap
/// provenance before accepting equal-shaped facts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootInventoryBindingFacts {
    boot_generation: u64,
    boot_attempt: u64,
    physical_slot_generation: u64,
    source_lease_epoch: u64,
    bundle_digest: [u8; 32],
    machine_policy_digest: [u8; 32],
    block_resource_digest: [u8; 32],
    inventory_digest: [u8; 32],
    resource_operation_floor: u64,
    inventory_transition_sequence: u64,
    timebase_frequency: u64,
    m1_local_source: Option<M1LocalSourceIdentity>,
}

impl BootInventoryBindingFacts {
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        boot_generation: u64,
        boot_attempt: u64,
        physical_slot_generation: u64,
        source_lease_epoch: u64,
        bundle_digest: [u8; 32],
        machine_policy_digest: [u8; 32],
        block_resource_digest: [u8; 32],
        inventory_digest: [u8; 32],
        resource_operation_floor: u64,
        inventory_transition_sequence: u64,
        timebase_frequency: u64,
    ) -> Option<Self> {
        if boot_generation == 0
            || boot_attempt == 0
            || physical_slot_generation == 0
            || source_lease_epoch == 0
            || digest_is_zero(&bundle_digest)
            || digest_is_zero(&machine_policy_digest)
            || digest_is_zero(&block_resource_digest)
            || digest_is_zero(&inventory_digest)
            || resource_operation_floor == 0
            || inventory_transition_sequence == 0
            || timebase_frequency == 0
        {
            return None;
        }
        Some(Self {
            m1_local_source: None,
            boot_generation,
            boot_attempt,
            physical_slot_generation,
            source_lease_epoch,
            bundle_digest,
            machine_policy_digest,
            block_resource_digest,
            inventory_digest,
            resource_operation_floor,
            inventory_transition_sequence,
            timebase_frequency,
        })
    }

    /// Attach the exact local source identity without changing the common source context.
    /// A previously tagged value cannot be downgraded or rebound to another local identity.
    pub fn with_m1_local_source(mut self, identity: Option<M1LocalSourceIdentity>) -> Option<Self> {
        if self.m1_local_source.is_some() && self.m1_local_source != identity {
            return None;
        }
        if let Some(local) = identity {
            if local.boot_attempt() != self.boot_attempt
                || local.physical_slot_generation() != self.physical_slot_generation
                || local.source_lease_epoch() != self.source_lease_epoch
                || local.local_digest() != self.bundle_digest
            {
                return None;
            }
        }
        self.m1_local_source = identity;
        Some(self)
    }

    pub const fn timebase_frequency(self) -> u64 { self.timebase_frequency }

    pub const fn m1_local_source(self) -> Option<M1LocalSourceIdentity> {
        self.m1_local_source
    }

    pub const fn boot_generation(self) -> u64 {
        self.boot_generation
    }
    pub const fn boot_attempt(self) -> u64 {
        self.boot_attempt
    }
    pub const fn physical_slot_generation(self) -> u64 {
        self.physical_slot_generation
    }
    pub const fn source_lease_epoch(self) -> u64 {
        self.source_lease_epoch
    }
    pub const fn bundle_digest(self) -> [u8; 32] {
        self.bundle_digest
    }
    pub const fn machine_policy_digest(self) -> [u8; 32] {
        self.machine_policy_digest
    }
    pub const fn block_resource_digest(self) -> [u8; 32] {
        self.block_resource_digest
    }
    pub const fn inventory_digest(self) -> [u8; 32] {
        self.inventory_digest
    }
    pub const fn resource_operation_floor(self) -> u64 {
        self.resource_operation_floor
    }
    pub const fn inventory_transition_sequence(self) -> u64 {
        self.inventory_transition_sequence
    }

    #[cfg(feature = "boot-handoff")]
    pub fn binding_digest(self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(INVENTORY_BOUND_DIGEST_DOMAIN);
        hasher.update(&self.boot_generation.to_le_bytes());
        hasher.update(&self.boot_attempt.to_le_bytes());
        hasher.update(&self.physical_slot_generation.to_le_bytes());
        hasher.update(&self.source_lease_epoch.to_le_bytes());
        hasher.update(&self.bundle_digest);
        hasher.update(&self.machine_policy_digest);
        hasher.update(&self.block_resource_digest);
        hasher.update(&self.inventory_digest);
        hasher.update(&self.resource_operation_floor.to_le_bytes());
        hasher.update(&self.inventory_transition_sequence.to_le_bytes());
        hasher.update(&self.timebase_frequency.to_le_bytes());
        match self.m1_local_source {
            Some(identity) => {
                hasher.update(&identity.canonical_bytes());
            }
            None => {
                hasher.update(&[0; 120]);
            }
        }
        *hasher.finalize().as_bytes()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandoffOwner {
    HiveBase,
    SoS,
}

impl HandoffOwner {
    pub const fn from_raw(raw: u16) -> Option<Self> {
        match raw {
            1 => Some(Self::HiveBase),
            2 => Some(Self::SoS),
            _ => None,
        }
    }

    pub const fn raw(self) -> u16 {
        match self {
            Self::HiveBase => 1,
            Self::SoS => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandoffOperation {
    SourcePresented,
    BindGeneration,
    CommitMaterialized,
    CommitRolledBack,
}

impl HandoffOperation {
    pub const fn from_raw(raw: u16) -> Option<Self> {
        match raw {
            1 => Some(Self::SourcePresented),
            2 => Some(Self::BindGeneration),
            3 => Some(Self::CommitMaterialized),
            4 => Some(Self::CommitRolledBack),
            _ => None,
        }
    }

    pub const fn raw(self) -> u16 {
        match self {
            Self::SourcePresented => 1,
            Self::BindGeneration => 2,
            Self::CommitMaterialized => 3,
            Self::CommitRolledBack => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandoffStatus {
    Request,
    Success,
    InvalidRequest,
    Stale,
    WrongState,
    Conflict,
    Failed,
}

impl HandoffStatus {
    pub const fn from_raw(raw: u16) -> Option<Self> {
        match raw {
            0 => Some(Self::Request),
            1 => Some(Self::Success),
            2 => Some(Self::InvalidRequest),
            3 => Some(Self::Stale),
            4 => Some(Self::WrongState),
            5 => Some(Self::Conflict),
            6 => Some(Self::Failed),
            _ => None,
        }
    }

    pub const fn raw(self) -> u16 {
        match self {
            Self::Request => 0,
            Self::Success => 1,
            Self::InvalidRequest => 2,
            Self::Stale => 3,
            Self::WrongState => 4,
            Self::Conflict => 5,
            Self::Failed => 6,
        }
    }

    const fn is_error(self) -> bool {
        matches!(
            self,
            Self::InvalidRequest | Self::Stale | Self::WrongState | Self::Conflict | Self::Failed
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootPrivateHandoffError {
    Truncated,
    InvalidPageBytes,
    InvalidMagic,
    UnsupportedVersion(u16),
    InvalidHeaderBytes,
    InvalidBodyBytes,
    UnknownOwner(u16),
    UnknownOperation(u16),
    UnknownStatus(u16),
    NonZeroFlags,
    NonZeroReserved,
    ZeroSequence,
    ZeroProvenance,
    InvalidSourceWindow,
    ZeroDigest,
    InvalidCombination,
    MessageDigestMismatch,
}

/// Public input value.  Fields remain private on the wire value; this plain parts object is only
/// a construction/validation input and carries no authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootPrivateHandoffParts {
    pub owner: HandoffOwner,
    pub operation: HandoffOperation,
    pub status: HandoffStatus,
    pub sequence: u64,
    pub correlation_digest: [u8; 32],
    pub boot_attempt: u64,
    pub physical_slot_generation: u64,
    pub source_lease_epoch: u64,
    pub bundle_bytes: u64,
    pub generation_sequence: u64,
    pub trust_policy_epoch: u64,
    pub source_window_id: u64,
    pub source_window_bytes: u64,
    pub boot_generation: u64,
    pub resource_operation_floor: u64,
    pub inventory_transition_sequence: u64,
    pub timebase_frequency: u64,
    pub bundle_digest: [u8; 32],
    pub machine_policy_digest: [u8; 32],
    pub block_resource_digest: [u8; 32],
    pub inventory_digest: [u8; 32],
    pub binding_digest: [u8; 32],
    pub operation_digest: [u8; 32],
    pub receipt_digest: [u8; 32],
    pub failure_reason: u64,
    pub root_set_digest: [u8; 32],
    pub m1_local_source: Option<M1LocalSourceIdentity>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootPrivateHandoffPage {
    parts: BootPrivateHandoffParts,
    message_digest: [u8; 32],
}

/// Authority-free proof that a success-response receipt digest was derived from the complete
/// canonical response shape. It grants no inventory authority; its private field only prevents
/// HiveBase modules from accepting an arbitrary nonzero byte array as a prepared terminal receipt.
#[cfg(feature = "boot-handoff")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootPrivateHandoffReceiptDigest([u8; 32]);

#[cfg(feature = "boot-handoff")]
impl BootPrivateHandoffReceiptDigest {
    pub const fn bytes(self) -> [u8; 32] {
        self.0
    }
}

impl BootPrivateHandoffPage {
    pub fn new(parts: BootPrivateHandoffParts) -> Result<Self, BootPrivateHandoffError> {
        validate_parts(&parts)?;
        Ok(Self {
            parts,
            message_digest: [0; 32],
        })
    }

    pub const fn m1_local_source(self) -> Option<M1LocalSourceIdentity> {
        self.parts.m1_local_source
    }

    pub const fn parts(self) -> BootPrivateHandoffParts {
        self.parts
    }

    pub const fn owner(self) -> HandoffOwner {
        self.parts.owner
    }
    pub const fn operation(self) -> HandoffOperation {
        self.parts.operation
    }
    pub const fn status(self) -> HandoffStatus {
        self.parts.status
    }
    pub const fn sequence(self) -> u64 {
        self.parts.sequence
    }
    pub const fn correlation_digest(self) -> [u8; 32] {
        self.parts.correlation_digest
    }
    pub const fn boot_attempt(self) -> u64 {
        self.parts.boot_attempt
    }
    pub const fn physical_slot_generation(self) -> u64 {
        self.parts.physical_slot_generation
    }
    pub const fn source_lease_epoch(self) -> u64 {
        self.parts.source_lease_epoch
    }
    pub const fn bundle_bytes(self) -> u64 {
        self.parts.bundle_bytes
    }
    pub const fn generation_sequence(self) -> u64 {
        self.parts.generation_sequence
    }
    pub const fn trust_policy_epoch(self) -> u64 {
        self.parts.trust_policy_epoch
    }
    pub const fn source_window_id(self) -> u64 {
        self.parts.source_window_id
    }
    pub const fn source_window_bytes(self) -> u64 {
        self.parts.source_window_bytes
    }
    pub const fn boot_generation(self) -> u64 {
        self.parts.boot_generation
    }
    pub const fn resource_operation_floor(self) -> u64 {
        self.parts.resource_operation_floor
    }
    pub const fn inventory_transition_sequence(self) -> u64 {
        self.parts.inventory_transition_sequence
    }
    pub const fn bundle_digest(self) -> [u8; 32] {
        self.parts.bundle_digest
    }
    pub const fn machine_policy_digest(self) -> [u8; 32] {
        self.parts.machine_policy_digest
    }
    pub const fn block_resource_digest(self) -> [u8; 32] {
        self.parts.block_resource_digest
    }
    pub const fn inventory_digest(self) -> [u8; 32] {
        self.parts.inventory_digest
    }
    pub const fn timebase_frequency(self) -> u64 { self.parts.timebase_frequency }
    pub const fn binding_digest(self) -> [u8; 32] {
        self.parts.binding_digest
    }
    pub const fn operation_digest(self) -> [u8; 32] {
        self.parts.operation_digest
    }
    pub const fn receipt_digest(self) -> [u8; 32] {
        self.parts.receipt_digest
    }
    pub const fn failure_reason(self) -> u64 {
        self.parts.failure_reason
    }
    pub const fn root_set_digest(self) -> [u8; 32] {
        self.parts.root_set_digest
    }
    pub const fn message_digest(self) -> [u8; 32] {
        self.message_digest
    }

    /// Encode canonical fields.  Without `boot-handoff`, the output deliberately has no
    /// integrity digest and therefore cannot be treated as a digest-verified view.
    /// With the feature enabled this method writes the domain-separated digest.
    pub fn encode(self) -> Result<[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES], BootPrivateHandoffError> {
        validate_parts(&self.parts)?;
        let mut bytes = [0u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES];
        encode_fields(&mut bytes, &self.parts);
        #[cfg(feature = "boot-handoff")]
        {
            let digest = message_digest(&bytes);
            bytes[80..112].copy_from_slice(&digest);
        }
        Ok(bytes)
    }

    /// Parse only canonical fields.  This operation never claims that `message_digest` was
    /// verified; callers requiring that property must use `parse_digest_verified`.
    pub fn parse_canonical(bytes: &[u8]) -> Result<Self, BootPrivateHandoffError> {
        if bytes.len() < BOOT_PRIVATE_HANDOFF_PAGE_BYTES {
            return Err(BootPrivateHandoffError::Truncated);
        }
        if bytes.len() != BOOT_PRIVATE_HANDOFF_PAGE_BYTES {
            return Err(BootPrivateHandoffError::InvalidPageBytes);
        }
        let parts = decode_fields(bytes)?;
        let mut digest = [0u8; 32];
        digest.copy_from_slice(&bytes[80..112]);
        Ok(Self {
            parts,
            message_digest: digest,
        })
    }

    #[cfg(feature = "boot-handoff")]
    pub fn parse_digest_verified(
        bytes: &[u8],
    ) -> Result<BootPrivateHandoffDigestVerifiedView<'_>, BootPrivateHandoffError> {
        let page = Self::parse_canonical(bytes)?;
        let expected = message_digest(bytes);
        if digest_is_zero(&page.message_digest)
            || !constant_time_eq_32(&expected, &page.message_digest)
        {
            return Err(BootPrivateHandoffError::MessageDigestMismatch);
        }
        Ok(BootPrivateHandoffDigestVerifiedView { page, bytes })
    }
}

/// Recompute the only valid receipt digest for a canonical HiveBase success response. The
/// message and receipt fields are both zero in the hashed page; the final encoder subsequently
/// covers the installed receipt with the ordinary whole-page integrity digest.
#[cfg(feature = "boot-handoff")]
pub fn boot_private_handoff_success_receipt_digest(
    parts: BootPrivateHandoffParts,
) -> Option<BootPrivateHandoffReceiptDigest> {
    let mut shaped = parts;
    shaped.receipt_digest = [1; 32];
    validate_parts_shape(&shaped).ok()?;
    if shaped.owner != HandoffOwner::HiveBase
        || shaped.status != HandoffStatus::Success
        || shaped.operation == HandoffOperation::SourcePresented
    {
        return None;
    }
    Some(BootPrivateHandoffReceiptDigest(
        success_receipt_digest_unchecked(parts),
    ))
}

#[cfg(feature = "boot-handoff")]
#[derive(Clone, Copy, Debug)]
pub struct BootPrivateHandoffDigestVerifiedView<'a> {
    page: BootPrivateHandoffPage,
    bytes: &'a [u8],
}

#[cfg(feature = "boot-handoff")]
impl<'a> BootPrivateHandoffDigestVerifiedView<'a> {
    pub const fn page(self) -> BootPrivateHandoffPage {
        self.page
    }
    pub fn bytes(self) -> &'a [u8] {
        self.bytes
    }
}

fn validate_parts(parts: &BootPrivateHandoffParts) -> Result<(), BootPrivateHandoffError> {
    if let Some(local) = parts.m1_local_source {
        let rounded = local
            .local_bytes()
            .checked_add(4095)
            .ok_or(BootPrivateHandoffError::InvalidCombination)?
            & !4095;
        if local.boot_attempt() != parts.boot_attempt
            || local.physical_slot_generation() != parts.physical_slot_generation
            || local.source_lease_epoch() != parts.source_lease_epoch
            || local.local_bytes() != parts.bundle_bytes
            || local.local_digest() != parts.bundle_digest
            || parts.source_window_id != local.source_lease_epoch()
            || parts.source_window_bytes != rounded
        {
            return Err(BootPrivateHandoffError::InvalidCombination);
        }
    }

    validate_parts_shape(parts)?;
    #[cfg(feature = "boot-handoff")]
    if parts.owner == HandoffOwner::HiveBase
        && parts.status == HandoffStatus::Success
        && parts.operation != HandoffOperation::SourcePresented
        && parts.receipt_digest != success_receipt_digest_unchecked(*parts)
    {
        return Err(BootPrivateHandoffError::InvalidCombination);
    }
    Ok(())
}

fn validate_parts_shape(parts: &BootPrivateHandoffParts) -> Result<(), BootPrivateHandoffError> {
    if parts.sequence == 0 {
        return Err(BootPrivateHandoffError::ZeroSequence);
    }
    if parts.boot_attempt == 0
        || parts.physical_slot_generation == 0
        || parts.source_lease_epoch == 0
        || parts.bundle_bytes == 0
        || parts.generation_sequence == 0
        || parts.trust_policy_epoch == 0
        || parts.source_window_id == 0
        || parts.source_window_bytes < parts.bundle_bytes
        || parts.source_window_bytes % 4096 != 0
        || (parts.boot_generation == 0 && parts.owner == HandoffOwner::SoS)
        || parts.resource_operation_floor == 0
        || parts.inventory_transition_sequence == 0
        || parts.timebase_frequency == 0
    {
        return if parts.source_window_bytes < parts.bundle_bytes
            || parts.source_window_bytes % 4096 != 0
        {
            Err(BootPrivateHandoffError::InvalidSourceWindow)
        } else {
            Err(BootPrivateHandoffError::ZeroProvenance)
        };
    }
    if digest_is_zero(&parts.bundle_digest)
        || digest_is_zero(&parts.machine_policy_digest)
        || digest_is_zero(&parts.block_resource_digest)
        || digest_is_zero(&parts.inventory_digest)
    {
        return Err(BootPrivateHandoffError::ZeroDigest);
    }
    if parts.correlation_digest == [0; 32] && parts.status != HandoffStatus::Success {
        // SourcePresented is the only response allowed to have no correlation.
        if !(parts.owner == HandoffOwner::HiveBase
            && parts.operation == HandoffOperation::SourcePresented
            && parts.status == HandoffStatus::Success)
        {
            return Err(BootPrivateHandoffError::InvalidCombination);
        }
    }
    if (parts.operation == HandoffOperation::CommitMaterialized
        && digest_is_zero(&parts.root_set_digest))
        || (parts.operation != HandoffOperation::CommitMaterialized
            && !digest_is_zero(&parts.root_set_digest))
    {
        return Err(BootPrivateHandoffError::InvalidCombination);
    }
    if parts.operation == HandoffOperation::SourcePresented {
        if parts.owner != HandoffOwner::HiveBase
            || parts.status != HandoffStatus::Success
            || parts.correlation_digest != [0; 32]
            || parts.boot_generation != 0
            || !digest_is_zero(&parts.binding_digest)
            || !digest_is_zero(&parts.operation_digest)
            || !digest_is_zero(&parts.receipt_digest)
            || parts.failure_reason != 0
        {
            return Err(BootPrivateHandoffError::InvalidCombination);
        }
        return Ok(());
    }

    let correlation_nonzero = !digest_is_zero(&parts.correlation_digest);
    if !correlation_nonzero || parts.boot_generation == 0 {
        return Err(BootPrivateHandoffError::InvalidCombination);
    }
    match (parts.owner, parts.status) {
        (HandoffOwner::SoS, HandoffStatus::Request) => {
            if parts.failure_reason != 0 || !digest_is_zero(&parts.receipt_digest) {
                return Err(BootPrivateHandoffError::InvalidCombination);
            }
            match parts.operation {
                HandoffOperation::BindGeneration => {
                    if !digest_is_zero(&parts.binding_digest)
                        || !digest_is_zero(&parts.operation_digest)
                    {
                        return Err(BootPrivateHandoffError::InvalidCombination);
                    }
                }
                HandoffOperation::CommitMaterialized | HandoffOperation::CommitRolledBack => {
                    if digest_is_zero(&parts.binding_digest)
                        || digest_is_zero(&parts.operation_digest)
                    {
                        return Err(BootPrivateHandoffError::InvalidCombination);
                    }
                }
                HandoffOperation::SourcePresented => unreachable!(),
            }
        }
        (HandoffOwner::HiveBase, HandoffStatus::Success) => {
            if parts.failure_reason != 0 {
                return Err(BootPrivateHandoffError::InvalidCombination);
            }
            if digest_is_zero(&parts.receipt_digest) {
                return Err(BootPrivateHandoffError::InvalidCombination);
            }
            match parts.operation {
                HandoffOperation::BindGeneration => {
                    if digest_is_zero(&parts.binding_digest)
                        || !digest_is_zero(&parts.operation_digest)
                    {
                        return Err(BootPrivateHandoffError::InvalidCombination);
                    }
                }
                HandoffOperation::CommitMaterialized | HandoffOperation::CommitRolledBack => {
                    if digest_is_zero(&parts.binding_digest)
                        || digest_is_zero(&parts.operation_digest)
                    {
                        return Err(BootPrivateHandoffError::InvalidCombination);
                    }
                }
                HandoffOperation::SourcePresented => unreachable!(),
            }
        }
        (HandoffOwner::HiveBase, status) if status.is_error() => {
            if parts.failure_reason == 0 || !digest_is_zero(&parts.receipt_digest) {
                return Err(BootPrivateHandoffError::InvalidCombination);
            }
        }
        _ => return Err(BootPrivateHandoffError::InvalidCombination),
    }
    Ok(())
}

fn decode_fields(bytes: &[u8]) -> Result<BootPrivateHandoffParts, BootPrivateHandoffError> {
    if bytes[0..8] != BOOT_PRIVATE_HANDOFF_MAGIC {
        return Err(BootPrivateHandoffError::InvalidMagic);
    }
    let version = read_u16(bytes, 8);
    if version != BOOT_PRIVATE_HANDOFF_VERSION {
        return Err(BootPrivateHandoffError::UnsupportedVersion(version));
    }
    if read_u16(bytes, 10) as usize != BOOT_PRIVATE_HANDOFF_HEADER_BYTES {
        return Err(BootPrivateHandoffError::InvalidHeaderBytes);
    }
    if read_u32(bytes, 12) as usize != BOOT_PRIVATE_HANDOFF_PAGE_BYTES {
        return Err(BootPrivateHandoffError::InvalidPageBytes);
    }
    let owner = HandoffOwner::from_raw(read_u16(bytes, 16))
        .ok_or(BootPrivateHandoffError::UnknownOwner(read_u16(bytes, 16)))?;
    let operation = HandoffOperation::from_raw(read_u16(bytes, 18)).ok_or(
        BootPrivateHandoffError::UnknownOperation(read_u16(bytes, 18)),
    )?;
    let status = HandoffStatus::from_raw(read_u16(bytes, 20))
        .ok_or(BootPrivateHandoffError::UnknownStatus(read_u16(bytes, 20)))?;
    if read_u16(bytes, 22) != 0
        || read_u32(bytes, 36) != 0
        || bytes[40..48].iter().any(|x| *x != 0)
        || bytes[112..128].iter().any(|x| *x != 0)
        || bytes[608..].iter().any(|x| *x != 0)
    {
        return Err(if read_u16(bytes, 22) != 0 {
            BootPrivateHandoffError::NonZeroFlags
        } else {
            BootPrivateHandoffError::NonZeroReserved
        });
    }
    if read_u32(bytes, 32) as usize != BOOT_PRIVATE_HANDOFF_BODY_BYTES {
        return Err(BootPrivateHandoffError::InvalidBodyBytes);
    }
    let mut correlation_digest = [0; 32];
    correlation_digest.copy_from_slice(&bytes[48..80]);
    let mut bundle_digest = [0; 32];
    bundle_digest.copy_from_slice(&bytes[224..256]);
    let mut machine_policy_digest = [0; 32];
    machine_policy_digest.copy_from_slice(&bytes[256..288]);
    let mut block_resource_digest = [0; 32];
    block_resource_digest.copy_from_slice(&bytes[288..320]);
    let mut inventory_digest = [0; 32];
    inventory_digest.copy_from_slice(&bytes[320..352]);
    let mut binding_digest = [0; 32];
    binding_digest.copy_from_slice(&bytes[352..384]);
    let mut operation_digest = [0; 32];
    operation_digest.copy_from_slice(&bytes[384..416]);
    let mut receipt_digest = [0; 32];
    receipt_digest.copy_from_slice(&bytes[416..448]);
    let mut root_set_digest = [0; 32];
    root_set_digest.copy_from_slice(&bytes[456..488]);
    let m1_local_source = if bytes[488..608].iter().all(|b| *b == 0) {
        None
    } else {
        Some(
            M1LocalSourceIdentity::from_canonical_bytes(&bytes[488..608])
                .ok_or(BootPrivateHandoffError::InvalidCombination)?,
        )
    };
    let parts = BootPrivateHandoffParts {
        owner,
        operation,
        status,
        sequence: read_u64(bytes, 24),
        correlation_digest,
        boot_attempt: read_u64(bytes, 128),
        physical_slot_generation: read_u64(bytes, 136),
        source_lease_epoch: read_u64(bytes, 144),
        bundle_bytes: read_u64(bytes, 152),
        generation_sequence: read_u64(bytes, 160),
        trust_policy_epoch: read_u64(bytes, 168),
        source_window_id: read_u64(bytes, 176),
        source_window_bytes: read_u64(bytes, 184),
        boot_generation: read_u64(bytes, 192),
        resource_operation_floor: read_u64(bytes, 200),
        inventory_transition_sequence: read_u64(bytes, 208),
        timebase_frequency: read_u64(bytes, 216),
        bundle_digest,
        machine_policy_digest,
        block_resource_digest,
        inventory_digest,
        binding_digest,
        operation_digest,
        receipt_digest,
        failure_reason: read_u64(bytes, 448),
        root_set_digest,
        m1_local_source,
    };
    validate_parts(&parts)?;
    Ok(parts)
}

fn encode_fields(
    bytes: &mut [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
    parts: &BootPrivateHandoffParts,
) {
    bytes[0..8].copy_from_slice(&BOOT_PRIVATE_HANDOFF_MAGIC);
    put_u16(bytes, 8, BOOT_PRIVATE_HANDOFF_VERSION);
    put_u16(bytes, 10, BOOT_PRIVATE_HANDOFF_HEADER_BYTES as u16);
    put_u32(bytes, 12, BOOT_PRIVATE_HANDOFF_PAGE_BYTES as u32);
    put_u16(bytes, 16, parts.owner.raw());
    put_u16(bytes, 18, parts.operation.raw());
    put_u16(bytes, 20, parts.status.raw());
    put_u64(bytes, 24, parts.sequence);
    put_u32(bytes, 32, BOOT_PRIVATE_HANDOFF_BODY_BYTES as u32);
    bytes[48..80].copy_from_slice(&parts.correlation_digest);
    put_u64(bytes, 128, parts.boot_attempt);
    put_u64(bytes, 136, parts.physical_slot_generation);
    put_u64(bytes, 144, parts.source_lease_epoch);
    put_u64(bytes, 152, parts.bundle_bytes);
    put_u64(bytes, 160, parts.generation_sequence);
    put_u64(bytes, 168, parts.trust_policy_epoch);
    put_u64(bytes, 176, parts.source_window_id);
    put_u64(bytes, 184, parts.source_window_bytes);
    put_u64(bytes, 192, parts.boot_generation);
    put_u64(bytes, 200, parts.resource_operation_floor);
    put_u64(bytes, 208, parts.inventory_transition_sequence);
    put_u64(bytes, 216, parts.timebase_frequency);
    bytes[224..256].copy_from_slice(&parts.bundle_digest);
    bytes[256..288].copy_from_slice(&parts.machine_policy_digest);
    bytes[288..320].copy_from_slice(&parts.block_resource_digest);
    bytes[320..352].copy_from_slice(&parts.inventory_digest);
    bytes[352..384].copy_from_slice(&parts.binding_digest);
    bytes[384..416].copy_from_slice(&parts.operation_digest);
    bytes[416..448].copy_from_slice(&parts.receipt_digest);
    put_u64(bytes, 448, parts.failure_reason);
    bytes[456..488].copy_from_slice(&parts.root_set_digest);
    if let Some(identity) = parts.m1_local_source {
        bytes[488..608].copy_from_slice(&identity.canonical_bytes());
    }
}

#[cfg(feature = "boot-handoff")]
fn message_digest(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(BOOT_PRIVATE_HANDOFF_DIGEST_DOMAIN);
    hasher.update(&bytes[..80]);
    hasher.update(&[0u8; 32]);
    hasher.update(&bytes[112..]);
    *hasher.finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
fn success_receipt_digest_unchecked(mut parts: BootPrivateHandoffParts) -> [u8; 32] {
    parts.receipt_digest = [0; 32];
    let mut bytes = [0u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES];
    encode_fields(&mut bytes, &parts);
    let mut hasher = blake3::Hasher::new();
    hasher.update(BOOT_PRIVATE_HANDOFF_RECEIPT_DIGEST_DOMAIN);
    hasher.update(&bytes);
    *hasher.finalize().as_bytes()
}

const fn digest_is_zero(digest: &[u8; 32]) -> bool {
    let mut index = 0;
    while index < digest.len() {
        if digest[index] != 0 {
            return false;
        }
        index += 1;
    }
    true
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ])
}

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    fn digest(value: u8) -> [u8; 32] {
        [value; 32]
    }
    fn base(
        owner: HandoffOwner,
        operation: HandoffOperation,
        status: HandoffStatus,
    ) -> BootPrivateHandoffParts {
        BootPrivateHandoffParts {
            owner,
            operation,
            status,
            sequence: 1,
            correlation_digest: digest(1),
            boot_attempt: 2,
            physical_slot_generation: 3,
            source_lease_epoch: 4,
            bundle_bytes: 4096,
            generation_sequence: 5,
            trust_policy_epoch: 6,
            source_window_id: 7,
            source_window_bytes: 8192,
            boot_generation: 8,
            resource_operation_floor: 9,
            inventory_transition_sequence: 10,
            timebase_frequency: 1_000_003,
            bundle_digest: digest(11),
            machine_policy_digest: digest(12),
            block_resource_digest: digest(13),
            inventory_digest: digest(14),
            binding_digest: digest(15),
            operation_digest: digest(16),
            receipt_digest: digest(17),
            failure_reason: 0,
            m1_local_source: None,
            root_set_digest: if operation == HandoffOperation::CommitMaterialized {
                digest(18)
            } else {
                [0; 32]
            },
        }
    }

    fn local_identity(system: bool) -> M1LocalSourceIdentity {
        M1LocalSourceIdentity::new(
            2,
            3,
            4,
            digest(19),
            system,
            if system { 11 } else { 12 },
            if system { 4096 } else { 8192 },
            4096,
            digest(11),
        )
        .unwrap()
    }

    fn m1_source_presented_parts(identity: M1LocalSourceIdentity) -> BootPrivateHandoffParts {
        let mut parts = base(
            HandoffOwner::HiveBase,
            HandoffOperation::SourcePresented,
            HandoffStatus::Success,
        );
        parts.correlation_digest = [0; 32];
        parts.boot_generation = 0;
        parts.binding_digest = [0; 32];
        parts.operation_digest = [0; 32];
        parts.receipt_digest = [0; 32];
        parts.boot_attempt = identity.boot_attempt();
        parts.physical_slot_generation = identity.physical_slot_generation();
        parts.source_lease_epoch = identity.source_lease_epoch();
        parts.bundle_bytes = identity.local_bytes();
        parts.bundle_digest = identity.local_digest();
        parts.source_window_id = identity.source_lease_epoch();
        parts.source_window_bytes = (identity.local_bytes() + 4095) & !4095;
        parts.m1_local_source = Some(identity);
        parts
    }

    #[test]
    fn doorbell_functions_follow_the_generation_and_are_disjoint_from_device_gateway() {
        assert_eq!(BOOT_PRIVATE_HANDOFF_EXTENSION, 0x5342_4831);
        assert_ne!(
            BOOT_PRIVATE_HANDOFF_EXTENSION,
            crate::device_gateway::DEVICE_GATEWAY_EXTENSION
        );
        assert_eq!(
            BootPrivateHandoffFunction::from_raw(0),
            Some(BootPrivateHandoffFunction::Exchange)
        );
        assert_eq!(BootPrivateHandoffFunction::Exchange.raw(), 0);
        assert_eq!(
            BootPrivateHandoffFunction::from_raw(1),
            Some(BootPrivateHandoffFunction::ResidentExchange)
        );
        assert_eq!(BootPrivateHandoffFunction::ResidentExchange.raw(), 1);
        assert_eq!(
            BootPrivateHandoffFunction::from_raw(2),
            if cfg!(feature = "c4-memory-import") {
                Some(BootPrivateHandoffFunction::WorkspaceMemoryExchange)
            } else {
                None
            }
        );
        assert_eq!(
            BootPrivateHandoffFunction::from_raw(3),
            if cfg!(feature = "c4-memory-import") {
                Some(BootPrivateHandoffFunction::LocalWorkspaceChannelBinding)
            } else {
                None
            }
        );
        assert_eq!(
            BootPrivateHandoffFunction::from_raw(4),
            if cfg!(feature = "c4-memory-import") {
                Some(BootPrivateHandoffFunction::LocalWorkspaceChannelSubmit)
            } else {
                None
            }
        );
        for (raw, function) in [
            (7, BootPrivateHandoffFunction::LocalWorkspaceTerminalSubmit),
            (8, BootPrivateHandoffFunction::LocalWorkspaceTerminalReceive),
            (9, BootPrivateHandoffFunction::LocalWorkspaceTerminalAcknowledge),
        ] {
            assert_eq!(BootPrivateHandoffFunction::from_raw(raw),
                if cfg!(feature = "c4-memory-import") { Some(function) } else { None });
            assert_eq!(function.raw(), raw);
        }
        assert_eq!(BootPrivateHandoffFunction::from_raw(u64::MAX), None);
    }

    fn binding_facts() -> BootInventoryBindingFacts {
        BootInventoryBindingFacts::new(
            1,
            2,
            3,
            4,
            digest(5),
            digest(6),
            digest(7),
            digest(8),
            9,
            10,
            1_000_003,
        )
        .unwrap()
    }

    #[test]
    fn inventory_binding_facts_reject_every_zero_authority_field() {
        let facts = binding_facts();
        let mut variants = [facts; 10];
        variants[0].boot_generation = 0;
        variants[1].boot_attempt = 0;
        variants[2].physical_slot_generation = 0;
        variants[3].source_lease_epoch = 0;
        variants[4].bundle_digest = [0; 32];
        variants[5].machine_policy_digest = [0; 32];
        variants[6].block_resource_digest = [0; 32];
        variants[7].inventory_digest = [0; 32];
        variants[8].resource_operation_floor = 0;
        variants[9].inventory_transition_sequence = 0;
        for invalid in variants {
            assert!(BootInventoryBindingFacts::new(
                invalid.boot_generation,
                invalid.boot_attempt,
                invalid.physical_slot_generation,
                invalid.source_lease_epoch,
                invalid.bundle_digest,
                invalid.machine_policy_digest,
                invalid.block_resource_digest,
                invalid.inventory_digest,
                invalid.resource_operation_floor,
                invalid.inventory_transition_sequence,
                1_000_003,
            )
            .is_none());
        }
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn inventory_binding_digest_binds_every_fact_in_canonical_order() {
        let facts = binding_facts();
        let baseline = facts.binding_digest();
        assert_ne!(baseline, [0; 32]);
        let mut variants = [facts; 10];
        variants[0].boot_generation ^= 1;
        variants[1].boot_attempt ^= 1;
        variants[2].physical_slot_generation ^= 1;
        variants[3].source_lease_epoch ^= 1;
        variants[4].bundle_digest[0] ^= 1;
        variants[5].machine_policy_digest[0] ^= 1;
        variants[6].block_resource_digest[0] ^= 1;
        variants[7].inventory_digest[0] ^= 1;
        variants[8].resource_operation_floor ^= 1;
        variants[9].inventory_transition_sequence ^= 1;
        for changed in variants {
            assert_ne!(changed.binding_digest(), baseline);
        }
    }

    #[test]
    fn inventory_binding_rejects_cross_wired_m1_source_identity() {
        let make_identity = |attempt, slot_generation, lease_epoch, workspace, local_digest| {
            M1LocalSourceIdentity::new(
                attempt,
                slot_generation,
                lease_epoch,
                digest(19),
                true,
                workspace,
                4096,
                4096,
                local_digest,
            )
            .unwrap()
        };
        let facts = binding_facts();
        let identity = make_identity(2, 3, 4, 11, digest(5));
        let bound = facts.with_m1_local_source(Some(identity)).unwrap();
        assert_eq!(bound.m1_local_source(), Some(identity));
        assert_eq!(bound.bundle_digest(), identity.local_digest());
        assert_eq!(bound.with_m1_local_source(Some(identity)), Some(bound));
        assert!(
            bound.with_m1_local_source(None).is_none(),
            "tagged bindings cannot be downgraded"
        );
        assert!(
            bound
                .with_m1_local_source(Some(make_identity(2, 3, 4, 12, digest(5))))
                .is_none(),
            "a binding cannot be rebound to a different local source"
        );

        for mismatched in [
            make_identity(22, 3, 4, 11, digest(5)),
            make_identity(2, 33, 4, 11, digest(5)),
            make_identity(2, 3, 44, 11, digest(5)),
            make_identity(2, 3, 4, 11, digest(55)),
        ] {
            assert!(
                facts.with_m1_local_source(Some(mismatched)).is_none(),
                "attempt, physical generation, lease epoch and local digest must match the binding"
            );
        }

        #[cfg(feature = "boot-handoff")]
        assert_ne!(
            bound.binding_digest(),
            facts.binding_digest(),
            "the exact 120-byte identity tuple is committed by the binding digest"
        );
    }

    #[test]
    fn source_presented_round_trips_canonical() {
        let mut parts = base(
            HandoffOwner::HiveBase,
            HandoffOperation::SourcePresented,
            HandoffStatus::Success,
        );
        parts.correlation_digest = [0; 32];
        parts.boot_generation = 0;
        parts.binding_digest = [0; 32];
        parts.operation_digest = [0; 32];
        parts.receipt_digest = [0; 32];
        let page = BootPrivateHandoffPage::new(parts).unwrap();
        let bytes = page.encode().unwrap();
        assert_eq!(
            BootPrivateHandoffPage::parse_canonical(&bytes)
                .unwrap()
                .parts(),
            parts
        );
    }

    #[test]
    fn m1_local_identity_round_trips_v2_and_legacy_v1_is_rejected() {
        for system in [true, false] {
            let identity = local_identity(system);
            let parts = m1_source_presented_parts(identity);
            let bytes = BootPrivateHandoffPage::new(parts)
                .unwrap()
                .encode()
                .unwrap();
            assert_eq!(&bytes[0..8], &BOOT_PRIVATE_HANDOFF_MAGIC);
            assert_eq!(read_u16(&bytes, 8), 2);
            assert_eq!(&bytes[488..608], &identity.canonical_bytes());
            assert!(bytes[608..].iter().all(|byte| *byte == 0));

            let decoded = BootPrivateHandoffPage::parse_canonical(&bytes).unwrap();
            assert_eq!(decoded.parts(), parts);
            assert_eq!(decoded.m1_local_source(), Some(identity));
            assert_eq!(decoded.bundle_digest(), identity.local_digest());
            assert_ne!(
                decoded.m1_local_source().unwrap().source_digest(),
                decoded.bundle_digest()
            );
        }

        let legacy_parts = base(
            HandoffOwner::HiveBase,
            HandoffOperation::SourcePresented,
            HandoffStatus::Success,
        );
        let mut legacy_parts = legacy_parts;
        legacy_parts.correlation_digest = [0; 32];
        legacy_parts.boot_generation = 0;
        legacy_parts.binding_digest = [0; 32];
        legacy_parts.operation_digest = [0; 32];
        legacy_parts.receipt_digest = [0; 32];
        let legacy_v2 = BootPrivateHandoffPage::new(legacy_parts)
            .unwrap()
            .encode()
            .unwrap();
        assert_eq!(&legacy_v2[488..608], &[0; 120]);
        assert_eq!(
            BootPrivateHandoffPage::parse_canonical(&legacy_v2)
                .unwrap()
                .m1_local_source(),
            None,
            "ordinary v2 source handoffs keep an explicitly absent identity"
        );
        let mut v1 = legacy_v2;
        v1[0..8].copy_from_slice(b"SOSBHP01");
        put_u16(&mut v1, 8, 1);
        assert_eq!(
            BootPrivateHandoffPage::parse_canonical(&v1).unwrap_err(),
            BootPrivateHandoffError::InvalidMagic,
            "v1 pages are hard-cut rather than interpreted as v2"
        );
    }

    #[test]
    fn m1_identity_requires_complete_tuple_and_rejects_cross_wired_source_fields() {
        let identity = local_identity(true);
        let valid = m1_source_presented_parts(identity);
        assert!(BootPrivateHandoffPage::new(valid).is_ok());

        let mut wrong_attempt = valid;
        wrong_attempt.boot_attempt += 1;
        let mut wrong_slot_generation = valid;
        wrong_slot_generation.physical_slot_generation += 1;
        let mut wrong_lease_epoch = valid;
        wrong_lease_epoch.source_lease_epoch += 1;
        let mut wrong_bundle_bytes = valid;
        wrong_bundle_bytes.bundle_bytes += 4096;
        wrong_bundle_bytes.source_window_bytes = 8192;
        let mut wrong_bundle_digest = valid;
        wrong_bundle_digest.bundle_digest = digest(44);
        let mut wrong_window_id = valid;
        wrong_window_id.source_window_id += 1;
        let mut wrong_window_bytes = valid;
        wrong_window_bytes.source_window_bytes = 8192;
        for mismatched in [
            wrong_attempt,
            wrong_slot_generation,
            wrong_lease_epoch,
            wrong_bundle_bytes,
            wrong_bundle_digest,
            wrong_window_id,
            wrong_window_bytes,
        ] {
            assert_eq!(
                BootPrivateHandoffPage::new(mismatched).unwrap_err(),
                BootPrivateHandoffError::InvalidCombination
            );
        }

        let encoded = BootPrivateHandoffPage::new(valid)
            .unwrap()
            .encode()
            .unwrap();
        let mut missing_workspace = encoded;
        missing_workspace[488 + 64..488 + 72].fill(0);
        assert_eq!(
            BootPrivateHandoffPage::parse_canonical(&missing_workspace).unwrap_err(),
            BootPrivateHandoffError::InvalidCombination,
            "a present identity with a missing required tuple field is invalid"
        );
        let mut nonzero_identity_reserved = encoded;
        nonzero_identity_reserved[488 + 57] = 1;
        assert_eq!(
            BootPrivateHandoffPage::parse_canonical(&nonzero_identity_reserved).unwrap_err(),
            BootPrivateHandoffError::InvalidCombination,
            "identity reserved bytes are validated within the 120-byte tuple"
        );
    }

    #[test]
    fn request_and_response_combinations_round_trip() {
        for operation in [
            HandoffOperation::BindGeneration,
            HandoffOperation::CommitMaterialized,
            HandoffOperation::CommitRolledBack,
        ] {
            let mut request = base(HandoffOwner::SoS, operation, HandoffStatus::Request);
            request.receipt_digest = [0; 32];
            if operation == HandoffOperation::BindGeneration {
                request.binding_digest = [0; 32];
                request.operation_digest = [0; 32];
            }
            let bytes = BootPrivateHandoffPage::new(request)
                .unwrap()
                .encode()
                .unwrap();
            assert_eq!(
                BootPrivateHandoffPage::parse_canonical(&bytes)
                    .unwrap()
                    .parts(),
                request
            );
            let mut response = base(HandoffOwner::HiveBase, operation, HandoffStatus::Success);
            if operation == HandoffOperation::BindGeneration {
                response.operation_digest = [0; 32];
            }
            #[cfg(feature = "boot-handoff")]
            {
                response.receipt_digest = boot_private_handoff_success_receipt_digest(response)
                    .unwrap()
                    .bytes();
            }
            #[cfg(not(feature = "boot-handoff"))]
            {
                // Without the digest feature this test covers only canonical shape/round-trip.
                response.receipt_digest = [0x44; 32];
            }
            let out = BootPrivateHandoffPage::new(response)
                .unwrap()
                .encode()
                .unwrap();
            assert_eq!(
                BootPrivateHandoffPage::parse_canonical(&out)
                    .unwrap()
                    .parts(),
                response
            );
        }
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn success_receipt_is_canonical_and_binds_the_exact_response() {
        let mut response = base(
            HandoffOwner::HiveBase,
            HandoffOperation::CommitMaterialized,
            HandoffStatus::Success,
        );
        assert_eq!(
            BootPrivateHandoffPage::new(response),
            Err(BootPrivateHandoffError::InvalidCombination)
        );
        response.receipt_digest = boot_private_handoff_success_receipt_digest(response)
            .unwrap()
            .bytes();
        assert!(BootPrivateHandoffPage::new(response).is_ok());

        let baseline = response.receipt_digest;
        let mut changed = response;
        changed.inventory_transition_sequence += 1;
        assert_ne!(
            boot_private_handoff_success_receipt_digest(changed)
                .unwrap()
                .bytes(),
            baseline
        );
        changed = response;
        changed.correlation_digest[0] ^= 1;
        assert_ne!(
            boot_private_handoff_success_receipt_digest(changed)
                .unwrap()
                .bytes(),
            baseline
        );
        changed = response;
        changed.operation_digest[0] ^= 1;
        assert_ne!(
            boot_private_handoff_success_receipt_digest(changed)
                .unwrap()
                .bytes(),
            baseline
        );
        changed = response;
        changed.root_set_digest[0] ^= 1;
        assert_ne!(
            boot_private_handoff_success_receipt_digest(changed)
                .unwrap()
                .bytes(),
            baseline
        );
    }

    #[test]
    fn errors_and_hostile_canonical_fields_fail() {
        let mut parts = base(
            HandoffOwner::SoS,
            HandoffOperation::BindGeneration,
            HandoffStatus::Request,
        );
        parts.binding_digest = [0; 32];
        parts.operation_digest = [0; 32];
        parts.receipt_digest = [0; 32];
        let page = BootPrivateHandoffPage::new(parts).unwrap();
        let good = page.encode().unwrap();
        let mut bad = good;
        bad[16] = 9;
        assert!(matches!(
            BootPrivateHandoffPage::parse_canonical(&bad),
            Err(BootPrivateHandoffError::UnknownOwner(_))
        ));
        let mut bad = good;
        bad[22] = 1;
        assert_eq!(
            BootPrivateHandoffPage::parse_canonical(&bad).unwrap_err(),
            BootPrivateHandoffError::NonZeroFlags
        );
        let mut bad = good;
        bad[608] = 1;
        assert_eq!(
            BootPrivateHandoffPage::parse_canonical(&bad).unwrap_err(),
            BootPrivateHandoffError::NonZeroReserved
        );
        let mut bad = good;
        bad[184] = 1;
        assert_eq!(
            BootPrivateHandoffPage::parse_canonical(&bad).unwrap_err(),
            BootPrivateHandoffError::InvalidSourceWindow
        );
        let mut bad = good;
        bad[80] = 1;
        assert!(BootPrivateHandoffPage::parse_canonical(&bad).is_ok());
    }

    #[test]
    fn zero_facts_and_wrong_operation_roles_fail_closed() {
        let mut bind = base(
            HandoffOwner::SoS,
            HandoffOperation::BindGeneration,
            HandoffStatus::Request,
        );
        bind.binding_digest = [0; 32];
        bind.operation_digest = [0; 32];
        bind.receipt_digest = [0; 32];

        let mut bad = bind;
        bad.sequence = 0;
        assert_eq!(
            BootPrivateHandoffPage::new(bad).unwrap_err(),
            BootPrivateHandoffError::ZeroSequence
        );
        let mut bad = bind;
        bad.boot_attempt = 0;
        assert_eq!(
            BootPrivateHandoffPage::new(bad).unwrap_err(),
            BootPrivateHandoffError::ZeroProvenance
        );
        let mut bad = bind;
        bad.bundle_digest = [0; 32];
        assert_eq!(
            BootPrivateHandoffPage::new(bad).unwrap_err(),
            BootPrivateHandoffError::ZeroDigest
        );
        let mut bad = bind;
        bad.source_window_bytes = 4097;
        assert_eq!(
            BootPrivateHandoffPage::new(bad).unwrap_err(),
            BootPrivateHandoffError::InvalidSourceWindow
        );
        let mut bad = bind;
        bad.correlation_digest = [0; 32];
        assert_eq!(
            BootPrivateHandoffPage::new(bad).unwrap_err(),
            BootPrivateHandoffError::InvalidCombination
        );
        let mut bad = bind;
        bad.owner = HandoffOwner::HiveBase;
        assert_eq!(
            BootPrivateHandoffPage::new(bad).unwrap_err(),
            BootPrivateHandoffError::InvalidCombination
        );
        let mut bad = bind;
        bad.status = HandoffStatus::Success;
        assert_eq!(
            BootPrivateHandoffPage::new(bad).unwrap_err(),
            BootPrivateHandoffError::InvalidCombination
        );

        let mut commit = base(
            HandoffOwner::SoS,
            HandoffOperation::CommitMaterialized,
            HandoffStatus::Request,
        );
        commit.receipt_digest = [0; 32];
        commit.binding_digest = [0; 32];
        assert_eq!(
            BootPrivateHandoffPage::new(commit).unwrap_err(),
            BootPrivateHandoffError::InvalidCombination
        );

        let mut error = base(
            HandoffOwner::HiveBase,
            HandoffOperation::CommitRolledBack,
            HandoffStatus::Conflict,
        );
        error.receipt_digest = [0; 32];
        error.failure_reason = 1;
        assert!(BootPrivateHandoffPage::new(error).is_ok());
        error.receipt_digest = digest(17);
        assert_eq!(
            BootPrivateHandoffPage::new(error).unwrap_err(),
            BootPrivateHandoffError::InvalidCombination
        );
    }

    #[test]
    fn unknown_tags_and_every_reserved_region_are_rejected() {
        let mut parts = base(
            HandoffOwner::SoS,
            HandoffOperation::BindGeneration,
            HandoffStatus::Request,
        );
        parts.binding_digest = [0; 32];
        parts.operation_digest = [0; 32];
        parts.receipt_digest = [0; 32];
        let good = BootPrivateHandoffPage::new(parts)
            .unwrap()
            .encode()
            .unwrap();

        let mut bad = good;
        put_u16(&mut bad, 18, u16::MAX);
        assert!(matches!(
            BootPrivateHandoffPage::parse_canonical(&bad),
            Err(BootPrivateHandoffError::UnknownOperation(_))
        ));
        let mut bad = good;
        put_u16(&mut bad, 20, u16::MAX);
        assert!(matches!(
            BootPrivateHandoffPage::parse_canonical(&bad),
            Err(BootPrivateHandoffError::UnknownStatus(_))
        ));
        for offset in [36usize, 40, 112, 216, 608, 4095] {
            let mut bad = good;
            bad[offset] = 1;
            assert_eq!(
                BootPrivateHandoffPage::parse_canonical(&bad).unwrap_err(),
                BootPrivateHandoffError::NonZeroReserved,
                "reserved byte {offset} must be zero"
            );
        }
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn integrity_digest_is_checked_constant_time() {
        let mut parts = base(
            HandoffOwner::SoS,
            HandoffOperation::BindGeneration,
            HandoffStatus::Request,
        );
        parts.binding_digest = [0; 32];
        parts.operation_digest = [0; 32];
        parts.receipt_digest = [0; 32];
        let page = BootPrivateHandoffPage::new(parts).unwrap();
        let bytes = page.encode().unwrap();
        assert!(BootPrivateHandoffPage::parse_digest_verified(&bytes).is_ok());
        let mut bad = bytes;
        bad[48] ^= 1;
        assert_eq!(
            BootPrivateHandoffPage::parse_digest_verified(&bad).unwrap_err(),
            BootPrivateHandoffError::MessageDigestMismatch
        );
    }
}
