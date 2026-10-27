//! D121 single-pass FDT parser and bounded platform resource inventory.
//!
//! This module is deliberately host-pure: it performs no MMIO and mutates no authority.  A
//! successful parse returns one complete `Discovered` fact set; any malformed input or profile
//! exhaustion returns an error before RAM, hart, or device consumers publish state.

#![allow(dead_code)]

use shared::{
    boot_bundle::{BootBundleSourceReleaseReceipt, BootBundleSourceRollbackReceipt},
    boot_private_handoff::{
        boot_private_handoff_success_receipt_digest, BootInventoryBindingFacts,
        BootPrivateHandoffParts, BootPrivateHandoffReceiptDigest, HandoffOperation, HandoffOwner,
        HandoffStatus,
    },
};

const FDT_MAGIC: u32 = 0xd00d_feed;
const FDT_BEGIN_NODE: u32 = 1;
const FDT_END_NODE: u32 = 2;
const FDT_PROP: u32 = 3;
const FDT_NOP: u32 = 4;
const FDT_END: u32 = 9;
const FDT_HEADER_BYTES: usize = 40;

pub const MAX_RESOURCE_NODES: usize = 96;
pub const MAX_RESOURCE_RANGES: usize = 96;
pub const MAX_HARTS: usize = 16;
pub const MAX_INTERRUPT_PROPERTIES: usize = 64;
const MAX_DEPTH: usize = 16;
const MAX_REGS_PER_NODE: usize = 8;
const MAX_RANGES_PER_BUS: usize = 8;
const MAX_RANGE_CELLS: usize = 64;
const MAX_INTERRUPT_CELLS: usize = 32;
#[cfg(target_arch = "riscv64")]
const MAX_DTB_BYTES: usize = 2 * 1024 * 1024;

const COMPAT_VIRTIO_MMIO: u32 = 1 << 0;
const COMPAT_UART: u32 = 1 << 1;
const COMPAT_PLIC: u32 = 1 << 2;
const COMPAT_CLINT: u32 = 1 << 3;
const COMPAT_CPU_INTC: u32 = 1 << 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapacityClass {
    BlobBytes,
    Node,
    Range,
    Hart,
    Interrupt,
    Depth,
    NodeReg,
    BusRange,
    RangeCells,
    InterruptCells,
    HartExecutionSlot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InventoryError {
    InvalidHeader,
    Truncated,
    InvalidStructure,
    GenerationFailed,
    InvalidCells,
    InvalidRange,
    AddressOverflow,
    MissingBusTranslation,
    RangeOutsideBusWindow,
    DuplicateHart,
    DuplicatePhandle,
    UnknownInterruptParent,
    InvalidInterruptSpecifier,
    UnsupportedResource {
        node: NodeId,
    },
    OverlappingRam,
    MmioIsolationConflict,
    ReservationOutsideRam,
    MissingEnabledRam,
    MissingEnabledHart,
    InitHartNotEnabled,
    ResourceBudgetExceeded {
        class: CapacityClass,
        required: usize,
        ceiling: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InventoryLimits {
    pub nodes: usize,
    pub ranges: usize,
    pub harts: usize,
    pub interrupts: usize,
}

impl InventoryLimits {
    pub const M1: Self = Self {
        nodes: MAX_RESOURCE_NODES,
        ranges: MAX_RESOURCE_RANGES,
        harts: MAX_HARTS,
        interrupts: MAX_INTERRUPT_PROPERTIES,
    };

    fn validate(self) -> Result<Self, InventoryError> {
        for (class, requested, ceiling) in [
            (CapacityClass::Node, self.nodes, MAX_RESOURCE_NODES),
            (CapacityClass::Range, self.ranges, MAX_RESOURCE_RANGES),
            (CapacityClass::Hart, self.harts, MAX_HARTS),
            (
                CapacityClass::Interrupt,
                self.interrupts,
                MAX_INTERRUPT_PROPERTIES,
            ),
        ] {
            if requested > ceiling {
                return Err(InventoryError::ResourceBudgetExceeded {
                    class,
                    required: requested,
                    ceiling,
                });
            }
        }
        Ok(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeId(u32);

impl NodeId {
    const NONE: Self = Self(0);
    const HEADER_RESERVATION: Self = Self(u32::MAX);

    fn from_structure_offset(offset: usize) -> Result<Self, InventoryError> {
        let raw = u32::try_from(offset)
            .ok()
            .and_then(|value| value.checked_add(1))
            .ok_or(InventoryError::InvalidStructure)?;
        Ok(Self(raw))
    }

    pub const fn raw(self) -> u32 {
        self.0
    }

    pub const fn is_present(self) -> bool {
        self.0 != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceKind {
    Empty,
    Ram,
    ReservedRam,
    Hart,
    Uart,
    VirtioMmioTransport,
    InterruptController,
    TimerIpi,
    MmioOther,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeKind {
    Empty,
    Ram,
    ReservedRam,
    FirmwareReservation,
    Mmio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResourceNode {
    pub id: NodeId,
    pub parent: NodeId,
    pub kind: ResourceKind,
    pub enabled: bool,
    pub compatible_hash: u64,
    pub phandle: u32,
    pub interrupt_cells: u8,
}

impl ResourceNode {
    const EMPTY: Self = Self {
        id: NodeId::NONE,
        parent: NodeId::NONE,
        kind: ResourceKind::Empty,
        enabled: false,
        compatible_hash: 0,
        phandle: 0,
        interrupt_cells: 0,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResourceRange {
    pub node: NodeId,
    pub kind: RangeKind,
    pub enabled: bool,
    pub base: u64,
    pub bytes: u64,
}

impl ResourceRange {
    const EMPTY: Self = Self {
        node: NodeId::NONE,
        kind: RangeKind::Empty,
        enabled: false,
        base: 0,
        bytes: 0,
    };

    pub fn end(self) -> Result<u64, InventoryError> {
        self.base
            .checked_add(self.bytes)
            .ok_or(InventoryError::AddressOverflow)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HartResource {
    pub node: NodeId,
    pub hart_id: u64,
    pub enabled: bool,
}

impl HartResource {
    const EMPTY: Self = Self {
        node: NodeId::NONE,
        hart_id: 0,
        enabled: false,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InterruptProperty {
    pub node: NodeId,
    pub parent_phandle: u32,
    pub extended: bool,
    pub cell_count: u8,
    pub cells: [u32; MAX_INTERRUPT_CELLS],
}

impl InterruptProperty {
    const EMPTY: Self = Self {
        node: NodeId::NONE,
        parent_phandle: 0,
        extended: false,
        cell_count: 0,
        cells: [0; MAX_INTERRUPT_CELLS],
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlatformInventory {
    timebase_frequency: Option<u64>,
    nodes: [ResourceNode; MAX_RESOURCE_NODES],
    node_count: usize,
    ranges: [ResourceRange; MAX_RESOURCE_RANGES],
    range_count: usize,
    harts: [HartResource; MAX_HARTS],
    hart_count: usize,
    interrupts: [InterruptProperty; MAX_INTERRUPT_PROPERTIES],
    interrupt_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InventoryTransitionError {
    InvalidRequest,
    WrongState,
    WrongHart,
    Conflict,
    SequenceExhausted,
}

/// Exact SoS-issued facts used to bind this discovered platform to one boot generation.
///
/// This request is not a selector and does not mint a BootGenerationId.  Every identity and
/// digest is supplied by the already-authoritative boot-generation path and is only checked here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootGenerationBindingRequest {
    boot_generation: u64,
    boot_attempt: u64,
    physical_slot_generation: u64,
    source_lease_epoch: u64,
    bundle_digest: [u8; 32],
    machine_policy_digest: [u8; 32],
    block_resource_digest: [u8; 32],
    discovered_inventory_digest: [u8; 32],
    resource_operation_floor: u64,
    timebase_frequency: u64,
    bundle_bytes: u64,
    generation_sequence: u64,
    trust_policy_epoch: u64,
    m1_local_source: Option<shared::boot_bundle::M1LocalSourceIdentity>,
}

impl BootGenerationBindingRequest {
    #[allow(clippy::too_many_arguments)]
    pub(crate) const fn new(
        boot_generation: u64,
        boot_attempt: u64,
        physical_slot_generation: u64,
        source_lease_epoch: u64,
        bundle_digest: [u8; 32],
        machine_policy_digest: [u8; 32],
        block_resource_digest: [u8; 32],
        discovered_inventory_digest: [u8; 32],
        resource_operation_floor: u64,
        timebase_frequency: u64,
    ) -> Option<Self> {
        if boot_generation == 0
            || boot_attempt == 0
            || physical_slot_generation == 0
            || source_lease_epoch == 0
            || resource_operation_floor == 0
            || timebase_frequency == 0
            || digest_is_zero(&bundle_digest)
            || digest_is_zero(&machine_policy_digest)
            || digest_is_zero(&block_resource_digest)
            || digest_is_zero(&discovered_inventory_digest)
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
            discovered_inventory_digest,
            resource_operation_floor,
            timebase_frequency,
            bundle_bytes: 0,
            generation_sequence: 0,
            trust_policy_epoch: 0,
        })
    }

    pub(crate) fn with_source_presentation(
        mut self,
        bundle_bytes: u64,
        generation_sequence: u64,
        trust_policy_epoch: u64,
    ) -> Option<Self> {
        if bundle_bytes == 0 || generation_sequence == 0 || trust_policy_epoch == 0 {
            return None;
        }
        self.bundle_bytes = bundle_bytes;
        self.generation_sequence = generation_sequence;
        self.trust_policy_epoch = trust_policy_epoch;
        Some(self)
    }

    pub(crate) fn with_m1_local_source(
        mut self,
        identity: Option<shared::boot_bundle::M1LocalSourceIdentity>,
    ) -> Option<Self> {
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

    pub(crate) const fn boot_generation(self) -> u64 {
        self.boot_generation
    }

    pub(crate) const fn boot_attempt(self) -> u64 {
        self.boot_attempt
    }

    pub(crate) const fn physical_slot_generation(self) -> u64 {
        self.physical_slot_generation
    }

    pub(crate) const fn source_lease_epoch(self) -> u64 {
        self.source_lease_epoch
    }

    pub(crate) const fn bundle_digest(self) -> [u8; 32] {
        self.bundle_digest
    }

    pub(crate) const fn machine_policy_digest(self) -> [u8; 32] {
        self.machine_policy_digest
    }

    pub(crate) const fn block_resource_digest(self) -> [u8; 32] {
        self.block_resource_digest
    }

    pub(crate) const fn discovered_inventory_digest(self) -> [u8; 32] {
        self.discovered_inventory_digest
    }

    pub(crate) const fn resource_operation_floor(self) -> u64 {
        self.resource_operation_floor
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InventoryBoundReceipt {
    facts: BootInventoryBindingFacts,
    binding_digest: [u8; 32],
    bundle_bytes: u64,
    generation_sequence: u64,
    trust_policy_epoch: u64,
}

impl InventoryBoundReceipt {
    pub(crate) const fn trust_policy_epoch(self) -> u64 {
        self.trust_policy_epoch
    }

    fn from_request(
        request: BootGenerationBindingRequest,
        transition_sequence: u64,
    ) -> Result<Self, InventoryTransitionError> {
        if transition_sequence == 0 {
            return Err(InventoryTransitionError::SequenceExhausted);
        }
        let facts = BootInventoryBindingFacts::new(
            request.boot_generation,
            request.boot_attempt,
            request.physical_slot_generation,
            request.source_lease_epoch,
            request.bundle_digest,
            request.machine_policy_digest,
            request.block_resource_digest,
            request.discovered_inventory_digest,
            request.resource_operation_floor,
            transition_sequence,
            request.timebase_frequency,
        )
        .and_then(|facts| facts.with_m1_local_source(request.m1_local_source))
        .ok_or(InventoryTransitionError::InvalidRequest)?;
        let binding_digest = facts.binding_digest();
        Ok(Self {
            facts,
            binding_digest,
            bundle_bytes: request.bundle_bytes,
            generation_sequence: request.generation_sequence,
            trust_policy_epoch: request.trust_policy_epoch,
        })
    }

    pub(crate) const fn m1_local_source(
        self,
    ) -> Option<shared::boot_bundle::M1LocalSourceIdentity> {
        self.facts.m1_local_source()
    }

    pub(crate) const fn boot_generation(self) -> u64 {
        self.facts.boot_generation()
    }

    pub(crate) const fn boot_attempt(self) -> u64 {
        self.facts.boot_attempt()
    }

    pub(crate) const fn physical_slot_generation(self) -> u64 {
        self.facts.physical_slot_generation()
    }

    pub(crate) const fn source_lease_epoch(self) -> u64 {
        self.facts.source_lease_epoch()
    }

    pub(crate) const fn bundle_digest(self) -> [u8; 32] {
        self.facts.bundle_digest()
    }

    pub(crate) const fn machine_policy_digest(self) -> [u8; 32] {
        self.facts.machine_policy_digest()
    }

    pub(crate) const fn block_resource_digest(self) -> [u8; 32] {
        self.facts.block_resource_digest()
    }

    pub(crate) const fn discovered_inventory_digest(self) -> [u8; 32] {
        self.facts.inventory_digest()
    }

    pub(crate) const fn resource_operation_floor(self) -> u64 {
        self.facts.resource_operation_floor()
    }

    pub(crate) const fn transition_sequence(self) -> u64 {
        self.facts.inventory_transition_sequence()
    }

    pub(crate) const fn binding_digest(self) -> [u8; 32] {
        self.binding_digest
    }

    pub(crate) const fn facts(self) -> BootInventoryBindingFacts {
        self.facts
    }

    fn matches_request(self, request: BootGenerationBindingRequest) -> bool {
        self.m1_local_source() == request.m1_local_source
            && self.bundle_bytes == request.bundle_bytes
            && self.generation_sequence == request.generation_sequence
            && self.trust_policy_epoch == request.trust_policy_epoch
            && self.boot_generation() == request.boot_generation
            && self.boot_attempt() == request.boot_attempt
            && self.physical_slot_generation() == request.physical_slot_generation
            && self.source_lease_epoch() == request.source_lease_epoch
            && self.bundle_digest() == request.bundle_digest
            && self.machine_policy_digest() == request.machine_policy_digest
            && self.block_resource_digest() == request.block_resource_digest
            && self.discovered_inventory_digest() == request.discovered_inventory_digest
            && self.resource_operation_floor() == request.resource_operation_floor
            && self.facts.timebase_frequency() == request.timebase_frequency
    }

    #[cfg(test)]
    pub(crate) fn from_test(
        request: BootGenerationBindingRequest,
        transition_sequence: u64,
    ) -> Option<Self> {
        Self::from_request(request, transition_sequence).ok()
    }
}

/// Exact typed terminal fact consumed by both the formal driver gate and the boot-private
/// response owner. It is copyable evidence, not mutation authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InventoryFrozenReceipt {
    bound: InventoryBoundReceipt,
    source_release: BootBundleSourceReleaseReceipt,
    source_window_id: u64,
    source_window_bytes: u64,
    transition_sequence: u64,
    response_receipt_digest: BootPrivateHandoffReceiptDigest,
}

impl InventoryFrozenReceipt {
    pub(crate) const fn bound(self) -> InventoryBoundReceipt {
        self.bound
    }

    pub(crate) const fn source_release(self) -> BootBundleSourceReleaseReceipt {
        self.source_release
    }

    pub(crate) const fn source_window_id(self) -> u64 {
        self.source_window_id
    }

    pub(crate) const fn source_window_bytes(self) -> u64 {
        self.source_window_bytes
    }

    pub(crate) const fn transition_sequence(self) -> u64 {
        self.transition_sequence
    }

    pub(crate) const fn resource_operation_floor(self) -> u64 {
        self.bound.resource_operation_floor()
    }

    pub(crate) const fn response_receipt_digest(self) -> [u8; 32] {
        self.response_receipt_digest.bytes()
    }
}

/// Exact rollback terminal. It intentionally has no conversion into `InventoryFrozenReceipt` and
/// can never authorize a normal driver lease.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InventoryFailedReceipt {
    bound: InventoryBoundReceipt,
    source_rollback: BootBundleSourceRollbackReceipt,
    source_window_id: u64,
    source_window_bytes: u64,
    transition_sequence: u64,
    response_receipt_digest: BootPrivateHandoffReceiptDigest,
}

impl InventoryFailedReceipt {
    pub(crate) const fn bound(self) -> InventoryBoundReceipt {
        self.bound
    }

    pub(crate) const fn source_rollback(self) -> BootBundleSourceRollbackReceipt {
        self.source_rollback
    }

    pub(crate) const fn transition_sequence(self) -> u64 {
        self.transition_sequence
    }

    pub(crate) const fn response_receipt_digest(self) -> [u8; 32] {
        self.response_receipt_digest.bytes()
    }
}

#[must_use = "a frozen inventory preflight must commit in the same composite transaction"]
pub(crate) struct PreparedInventoryFrozen {
    previous_transition_sequence: u64,
    receipt: InventoryFrozenReceipt,
}

#[must_use = "a failed inventory preflight must commit in the same composite transaction"]
pub(crate) struct PreparedInventoryFailed {
    previous_transition_sequence: u64,
    receipt: InventoryFailedReceipt,
}

impl PlatformInventory {
    const fn empty() -> Self {
        Self {
            timebase_frequency: None,
            nodes: [ResourceNode::EMPTY; MAX_RESOURCE_NODES],
            node_count: 0,
            ranges: [ResourceRange::EMPTY; MAX_RESOURCE_RANGES],
            range_count: 0,
            harts: [HartResource::EMPTY; MAX_HARTS],
            hart_count: 0,
            interrupts: [InterruptProperty::EMPTY; MAX_INTERRUPT_PROPERTIES],
            interrupt_count: 0,
        }
    }

    pub const fn timebase_frequency(&self) -> Option<u64> {
        self.timebase_frequency
    }

    pub fn nodes(&self) -> &[ResourceNode] {
        &self.nodes[..self.node_count]
    }

    pub fn ranges(&self) -> &[ResourceRange] {
        &self.ranges[..self.range_count]
    }

    pub fn harts(&self) -> &[HartResource] {
        &self.harts[..self.hart_count]
    }

    pub fn interrupts(&self) -> &[InterruptProperty] {
        &self.interrupts[..self.interrupt_count]
    }

    /// Return the canonical binding fingerprint for this one parsed inventory.
    ///
    /// This is a boot-attempt binding fingerprint, not a disk identity, BootGenerationId, or
    /// resource selector.  Per-resource policy digests remain the responsibility of the device
    /// authority.  Only the populated prefixes participate; unused capacity is deliberately not
    /// part of the identity.
    pub(crate) fn canonical_digest(&self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS PlatformInventory v2\0");
        update_u64(&mut hasher, self.timebase_frequency.unwrap_or(0));
        update_u32(&mut hasher, self.node_count as u32);
        update_u32(&mut hasher, self.range_count as u32);
        update_u32(&mut hasher, self.hart_count as u32);
        update_u32(&mut hasher, self.interrupt_count as u32);

        for node in self.nodes() {
            let record_bytes = 4 + 4 + 2 + 1 + 8 + 4 + 1;
            update_record_header(&mut hasher, b'N', record_bytes);
            update_u32(&mut hasher, node.id.raw());
            update_u32(&mut hasher, node.parent.raw());
            update_u16(&mut hasher, resource_kind_tag(node.kind));
            hasher.update(&[node.enabled as u8]);
            update_u64(&mut hasher, node.compatible_hash);
            update_u32(&mut hasher, node.phandle);
            hasher.update(&[node.interrupt_cells]);
        }

        for range in self.ranges() {
            let record_bytes = 4 + 2 + 1 + 8 + 8;
            update_record_header(&mut hasher, b'R', record_bytes);
            update_u32(&mut hasher, range.node.raw());
            update_u16(&mut hasher, range_kind_tag(range.kind));
            hasher.update(&[range.enabled as u8]);
            update_u64(&mut hasher, range.base);
            update_u64(&mut hasher, range.bytes);
        }

        for hart in self.harts() {
            let record_bytes = 4 + 8 + 1;
            update_record_header(&mut hasher, b'H', record_bytes);
            update_u32(&mut hasher, hart.node.raw());
            update_u64(&mut hasher, hart.hart_id);
            hasher.update(&[hart.enabled as u8]);
        }

        for interrupt in self.interrupts() {
            let cell_bytes = usize::from(interrupt.cell_count) * 4;
            let record_bytes = 4 + 4 + 1 + 1 + cell_bytes;
            update_record_header(&mut hasher, b'I', record_bytes as u32);
            update_u32(&mut hasher, interrupt.node.raw());
            update_u32(&mut hasher, interrupt.parent_phandle);
            hasher.update(&[interrupt.extended as u8, interrupt.cell_count]);
            for cell in &interrupt.cells[..usize::from(interrupt.cell_count)] {
                update_u32(&mut hasher, *cell);
            }
        }

        *hasher.finalize().as_bytes()
    }

    pub fn first_enabled_ram(&self) -> Option<ResourceRange> {
        self.ranges()
            .iter()
            .copied()
            .find(|range| range.kind == RangeKind::Ram && range.enabled)
    }

    pub fn enabled_hart_mask(
        &self,
        execution_slots: usize,
        init_hart: usize,
    ) -> Result<usize, InventoryError> {
        if execution_slots == 0 || execution_slots > usize::BITS as usize {
            return Err(capacity(
                CapacityClass::HartExecutionSlot,
                execution_slots,
                usize::BITS as usize,
            ));
        }
        let mut mask = 0usize;
        for hart in self.harts().iter().filter(|hart| hart.enabled) {
            let hart_id = usize::try_from(hart.hart_id).map_err(|_| {
                capacity(
                    CapacityClass::HartExecutionSlot,
                    usize::MAX,
                    execution_slots,
                )
            })?;
            if hart_id >= execution_slots {
                return Err(capacity(
                    CapacityClass::HartExecutionSlot,
                    hart_id.saturating_add(1),
                    execution_slots,
                ));
            }
            mask |= 1usize << hart_id;
        }
        if init_hart >= execution_slots || mask & (1usize << init_hart) == 0 {
            return Err(InventoryError::InitHartNotEnabled);
        }
        Ok(mask)
    }

    fn push_node(
        &mut self,
        limits: InventoryLimits,
        node: ResourceNode,
    ) -> Result<(), InventoryError> {
        if self.node_count >= limits.nodes {
            return Err(capacity(
                CapacityClass::Node,
                self.node_count + 1,
                limits.nodes,
            ));
        }
        self.nodes[self.node_count] = node;
        self.node_count += 1;
        Ok(())
    }

    fn push_range(
        &mut self,
        limits: InventoryLimits,
        range: ResourceRange,
    ) -> Result<(), InventoryError> {
        if self.range_count >= limits.ranges {
            return Err(capacity(
                CapacityClass::Range,
                self.range_count + 1,
                limits.ranges,
            ));
        }
        self.ranges[self.range_count] = range;
        self.range_count += 1;
        Ok(())
    }

    fn push_hart(
        &mut self,
        limits: InventoryLimits,
        hart: HartResource,
    ) -> Result<(), InventoryError> {
        if self.hart_count >= limits.harts {
            return Err(capacity(
                CapacityClass::Hart,
                self.hart_count + 1,
                limits.harts,
            ));
        }
        self.harts[self.hart_count] = hart;
        self.hart_count += 1;
        Ok(())
    }

    fn push_interrupt(
        &mut self,
        limits: InventoryLimits,
        interrupt: InterruptProperty,
    ) -> Result<(), InventoryError> {
        if self.interrupt_count >= limits.interrupts {
            return Err(capacity(
                CapacityClass::Interrupt,
                self.interrupt_count + 1,
                limits.interrupts,
            ));
        }
        self.interrupts[self.interrupt_count] = interrupt;
        self.interrupt_count += 1;
        Ok(())
    }

    fn validate(&self) -> Result<(), InventoryError> {
        if !self
            .ranges()
            .iter()
            .any(|range| range.kind == RangeKind::Ram && range.enabled)
        {
            return Err(InventoryError::MissingEnabledRam);
        }
        if !self.harts().iter().any(|hart| hart.enabled) {
            return Err(InventoryError::MissingEnabledHart);
        }

        for (index, hart) in self.harts().iter().enumerate() {
            if self.harts()[index + 1..]
                .iter()
                .any(|other| other.hart_id == hart.hart_id)
            {
                return Err(InventoryError::DuplicateHart);
            }
        }

        for (index, node) in self.nodes().iter().enumerate() {
            if node.phandle != 0
                && self.nodes()[index + 1..]
                    .iter()
                    .any(|other| other.phandle == node.phandle)
            {
                return Err(InventoryError::DuplicatePhandle);
            }
        }

        let ram = self.ranges();
        for (index, left) in ram.iter().enumerate() {
            if left.kind != RangeKind::Ram || !left.enabled {
                continue;
            }
            for right in &ram[index + 1..] {
                if right.kind == RangeKind::Ram && right.enabled && overlaps(*left, *right)? {
                    return Err(InventoryError::OverlappingRam);
                }
            }
        }
        for reservation in ram.iter().filter(|range| {
            range.enabled
                && matches!(
                    range.kind,
                    RangeKind::ReservedRam | RangeKind::FirmwareReservation
                )
        }) {
            let reservation_end = reservation.end()?;
            if !reservation_covered_by_ram(&ram, reservation.base, reservation_end)? {
                return Err(InventoryError::ReservationOutsideRam);
            }
        }

        // Device mappings are page-granular. A narrow DTB window may be rounded out only when
        // every byte in the resulting pages belongs exclusively to that device. RAM and
        // firmware/DTB reservations feed the frame ledger, so admitting either here would let
        // the same physical page become both driver MMIO and allocatable memory.
        for device in self.nodes().iter().filter(|node| {
            node.enabled
                && matches!(
                    node.kind,
                    ResourceKind::Uart | ResourceKind::VirtioMmioTransport
                )
        }) {
            for owned in ram.iter().filter(|range| {
                range.enabled && range.kind == RangeKind::Mmio && range.node == device.id
            }) {
                let page_start = owned.base & !0xfff;
                let page_end = owned
                    .end()?
                    .checked_add(0xfff)
                    .ok_or(InventoryError::AddressOverflow)?
                    & !0xfff;
                for other in ram.iter().filter(|range| {
                    range.enabled
                        && match range.kind {
                            RangeKind::Ram
                            | RangeKind::ReservedRam
                            | RangeKind::FirmwareReservation => true,
                            RangeKind::Mmio => range.node != device.id,
                            RangeKind::Empty => false,
                        }
                }) {
                    if page_start < other.end()? && other.base < page_end {
                        return Err(InventoryError::MmioIsolationConflict);
                    }
                }
            }
        }

        for interrupt in self.interrupts() {
            if interrupt.extended {
                let mut cursor = 0usize;
                while cursor < interrupt.cell_count as usize {
                    let phandle = interrupt.cells[cursor];
                    let parent = self
                        .nodes()
                        .iter()
                        .find(|node| node.phandle == phandle)
                        .ok_or(InventoryError::UnknownInterruptParent)?;
                    if parent.interrupt_cells == 0 {
                        return Err(InventoryError::InvalidInterruptSpecifier);
                    }
                    cursor = cursor
                        .checked_add(1 + parent.interrupt_cells as usize)
                        .ok_or(InventoryError::AddressOverflow)?;
                }
                if cursor != interrupt.cell_count as usize {
                    return Err(InventoryError::InvalidInterruptSpecifier);
                }
            } else {
                let parent = self
                    .nodes()
                    .iter()
                    .find(|node| node.phandle == interrupt.parent_phandle)
                    .ok_or(InventoryError::UnknownInterruptParent)?;
                if parent.interrupt_cells == 0
                    || interrupt.cell_count as usize % parent.interrupt_cells as usize != 0
                {
                    return Err(InventoryError::InvalidInterruptSpecifier);
                }
            }
        }
        // Every interrupt was retained and its parent/specifier checked above. An enabled
        // IRQ-only node with no supported kind cannot be published as a topology-only fact.
        for node in self.nodes().iter().filter(|node| {
            node.enabled
                && node.kind == ResourceKind::Empty
                && self
                    .interrupts()
                    .iter()
                    .any(|interrupt| interrupt.node == node.id)
        }) {
            return Err(InventoryError::UnsupportedResource { node: node.id });
        }
        Ok(())
    }
}

const fn resource_kind_tag(kind: ResourceKind) -> u16 {
    match kind {
        ResourceKind::Empty => 0,
        ResourceKind::Ram => 1,
        ResourceKind::ReservedRam => 2,
        ResourceKind::Hart => 3,
        ResourceKind::Uart => 4,
        ResourceKind::VirtioMmioTransport => 5,
        ResourceKind::InterruptController => 6,
        ResourceKind::TimerIpi => 7,
        ResourceKind::MmioOther => 8,
    }
}

const fn range_kind_tag(kind: RangeKind) -> u16 {
    match kind {
        RangeKind::Empty => 0,
        RangeKind::Ram => 1,
        RangeKind::ReservedRam => 2,
        RangeKind::FirmwareReservation => 3,
        RangeKind::Mmio => 4,
    }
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

fn update_record_header(hasher: &mut blake3::Hasher, class: u8, record_bytes: u32) {
    hasher.update(&[class]);
    update_u32(hasher, record_bytes);
}

fn update_u16(hasher: &mut blake3::Hasher, value: u16) {
    hasher.update(&value.to_le_bytes());
}

fn update_u32(hasher: &mut blake3::Hasher, value: u32) {
    hasher.update(&value.to_le_bytes());
}

fn update_u64(hasher: &mut blake3::Hasher, value: u64) {
    hasher.update(&value.to_le_bytes());
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotState {
    Empty,
    Discovered,
    Bound(InventoryBoundReceipt),
    Frozen(InventoryFrozenReceipt),
    DiscoveryFailed(InventoryError),
    GenerationFailed(InventoryFailedReceipt),
}

#[derive(Clone, Copy)]
struct InventoryAuthorityState {
    state: SlotState,
    writer_hart: usize,
    transition_sequence: u64,
}

impl InventoryAuthorityState {
    const fn empty() -> Self {
        Self {
            state: SlotState::Empty,
            writer_hart: usize::MAX,
            transition_sequence: 0,
        }
    }

    fn record_discovered(&mut self, writer_hart: usize) -> Result<(), InventoryTransitionError> {
        if !matches!(self.state, SlotState::Empty) {
            return Err(InventoryTransitionError::WrongState);
        }
        self.writer_hart = writer_hart;
        self.transition_sequence = 1;
        self.state = SlotState::Discovered;
        Ok(())
    }

    fn fail(&mut self, error: InventoryError) {
        self.state = SlotState::DiscoveryFailed(error);
    }

    fn is_visible(&self) -> bool {
        matches!(
            self.state,
            SlotState::Discovered | SlotState::Bound(_) | SlotState::Frozen(_)
        )
    }

    fn frozen_receipt(&self) -> Option<InventoryFrozenReceipt> {
        match self.state {
            SlotState::Frozen(receipt) => Some(receipt),
            _ => None,
        }
    }

    fn discovered_transition_sequence(
        &self,
        caller_hart: usize,
    ) -> Result<u64, InventoryTransitionError> {
        if caller_hart != self.writer_hart {
            return Err(InventoryTransitionError::WrongHart);
        }
        match self.state {
            SlotState::Discovered => Ok(self.transition_sequence),
            SlotState::Empty
            | SlotState::Bound(_)
            | SlotState::Frozen(_)
            | SlotState::DiscoveryFailed(_)
            | SlotState::GenerationFailed(_) => Err(InventoryTransitionError::WrongState),
        }
    }

    fn terminal_sequence(
        &self,
        bound: InventoryBoundReceipt,
        caller_hart: usize,
    ) -> Result<u64, InventoryTransitionError> {
        if caller_hart != self.writer_hart {
            return Err(InventoryTransitionError::WrongHart);
        }
        match self.state {
            SlotState::Bound(current) if current == bound => self
                .transition_sequence
                .checked_add(1)
                .ok_or(InventoryTransitionError::SequenceExhausted),
            SlotState::Bound(_) => Err(InventoryTransitionError::Conflict),
            SlotState::Empty
            | SlotState::Discovered
            | SlotState::Frozen(_)
            | SlotState::DiscoveryFailed(_)
            | SlotState::GenerationFailed(_) => Err(InventoryTransitionError::WrongState),
        }
    }

    fn bind_boot_generation(
        &mut self,
        request: BootGenerationBindingRequest,
        actual_inventory_digest: [u8; 32],
        actual_timebase_frequency: Option<u64>,
        caller_hart: usize,
    ) -> Result<InventoryBoundReceipt, InventoryTransitionError> {
        match self.state {
            SlotState::Discovered => {
                if caller_hart != self.writer_hart {
                    return Err(InventoryTransitionError::WrongHart);
                }
                if request.discovered_inventory_digest != actual_inventory_digest
                    || actual_timebase_frequency != Some(request.timebase_frequency)
                {
                    return Err(InventoryTransitionError::Conflict);
                }
                let transition_sequence = self
                    .transition_sequence
                    .checked_add(1)
                    .ok_or(InventoryTransitionError::SequenceExhausted)?;
                let receipt = InventoryBoundReceipt::from_request(request, transition_sequence)?;
                self.state = SlotState::Bound(receipt);
                self.transition_sequence = transition_sequence;
                Ok(receipt)
            }
            SlotState::Bound(receipt) => {
                if caller_hart != self.writer_hart {
                    return Err(InventoryTransitionError::WrongHart);
                }
                if !receipt.matches_request(request) {
                    return Err(InventoryTransitionError::Conflict);
                }
                Ok(receipt)
            }
            SlotState::Empty
            | SlotState::Frozen(_)
            | SlotState::DiscoveryFailed(_)
            | SlotState::GenerationFailed(_) => Err(InventoryTransitionError::WrongState),
        }
    }

    fn preflight_frozen(
        &self,
        bound: InventoryBoundReceipt,
        source_release: BootBundleSourceReleaseReceipt,
        response: BootPrivateHandoffParts,
        caller_hart: usize,
    ) -> Result<PreparedInventoryFrozen, InventoryTransitionError> {
        let terminal_sequence = self.terminal_sequence(bound, caller_hart)?;
        let receipt_digest = validate_terminal_response(
            bound,
            response,
            HandoffOperation::CommitMaterialized,
            terminal_sequence,
            source_release.operation_digest(),
        )?;
        if (source_release.m1_local_source().is_some()
            && source_release.root_set_digest() != response.root_set_digest)
            || source_release.m1_local_source() != bound.m1_local_source()
            || source_release.boot_attempt() != bound.boot_attempt()
            || source_release.physical_slot_generation() != bound.physical_slot_generation()
            || source_release.source_lease_epoch() != bound.source_lease_epoch()
            || source_release.boot_generation() != bound.boot_generation()
            || source_release.bundle_digest() != bound.bundle_digest()
        {
            return Err(InventoryTransitionError::Conflict);
        }
        Ok(PreparedInventoryFrozen {
            previous_transition_sequence: self.transition_sequence,
            receipt: InventoryFrozenReceipt {
                bound,
                source_release,
                source_window_id: response.source_window_id,
                source_window_bytes: response.source_window_bytes,
                transition_sequence: terminal_sequence,
                response_receipt_digest: receipt_digest,
            },
        })
    }

    fn commit_frozen(&mut self, prepared: PreparedInventoryFrozen) -> InventoryFrozenReceipt {
        assert_eq!(
            self.transition_sequence,
            prepared.previous_transition_sequence
        );
        assert_eq!(
            self.state,
            SlotState::Bound(prepared.receipt.bound),
            "inventory terminal preflight fixed the exact bound generation"
        );
        assert_eq!(
            self.transition_sequence.checked_add(1),
            Some(prepared.receipt.transition_sequence)
        );
        self.transition_sequence = prepared.receipt.transition_sequence;
        self.state = SlotState::Frozen(prepared.receipt);
        prepared.receipt
    }

    fn preflight_failed(
        &self,
        bound: InventoryBoundReceipt,
        source_rollback: BootBundleSourceRollbackReceipt,
        response: BootPrivateHandoffParts,
        caller_hart: usize,
    ) -> Result<PreparedInventoryFailed, InventoryTransitionError> {
        let terminal_sequence = self.terminal_sequence(bound, caller_hart)?;
        let receipt_digest = validate_terminal_response(
            bound,
            response,
            HandoffOperation::CommitRolledBack,
            terminal_sequence,
            source_rollback.rollback_digest(),
        )?;
        if source_rollback.m1_local_source() != bound.m1_local_source()
            || source_rollback.boot_attempt() != bound.boot_attempt()
            || source_rollback.physical_slot_generation() != bound.physical_slot_generation()
            || source_rollback.source_lease_epoch() != bound.source_lease_epoch()
            || source_rollback.boot_generation() != bound.boot_generation()
            || source_rollback.bundle_digest() != bound.bundle_digest()
        {
            return Err(InventoryTransitionError::Conflict);
        }
        Ok(PreparedInventoryFailed {
            previous_transition_sequence: self.transition_sequence,
            receipt: InventoryFailedReceipt {
                bound,
                source_rollback,
                source_window_id: response.source_window_id,
                source_window_bytes: response.source_window_bytes,
                transition_sequence: terminal_sequence,
                response_receipt_digest: receipt_digest,
            },
        })
    }

    fn commit_failed(&mut self, prepared: PreparedInventoryFailed) -> InventoryFailedReceipt {
        assert_eq!(
            self.transition_sequence,
            prepared.previous_transition_sequence
        );
        assert_eq!(
            self.state,
            SlotState::Bound(prepared.receipt.bound),
            "inventory rollback preflight fixed the exact bound generation"
        );
        assert_eq!(
            self.transition_sequence.checked_add(1),
            Some(prepared.receipt.transition_sequence)
        );
        self.transition_sequence = prepared.receipt.transition_sequence;
        self.state = SlotState::GenerationFailed(prepared.receipt);
        prepared.receipt
    }
}

fn validate_terminal_response(
    bound: InventoryBoundReceipt,
    response: BootPrivateHandoffParts,
    operation: HandoffOperation,
    terminal_sequence: u64,
    operation_digest: [u8; 32],
) -> Result<BootPrivateHandoffReceiptDigest, InventoryTransitionError> {
    let receipt_digest = boot_private_handoff_success_receipt_digest(response)
        .ok_or(InventoryTransitionError::InvalidRequest)?;
    if response.owner != HandoffOwner::HiveBase
        || response.operation != operation
        || response.status != HandoffStatus::Success
        || response.m1_local_source != bound.m1_local_source()
        || response.boot_generation != bound.boot_generation()
        || response.boot_attempt != bound.boot_attempt()
        || response.physical_slot_generation != bound.physical_slot_generation()
        || response.source_lease_epoch != bound.source_lease_epoch()
        || (bound.m1_local_source().is_some()
            && (response.bundle_bytes != bound.bundle_bytes
                || response.generation_sequence != bound.generation_sequence
                || response.trust_policy_epoch != bound.trust_policy_epoch))
        || response.resource_operation_floor != bound.resource_operation_floor()
        || response.inventory_transition_sequence != terminal_sequence
        || response.bundle_digest != bound.bundle_digest()
        || response.machine_policy_digest != bound.machine_policy_digest()
        || response.block_resource_digest != bound.block_resource_digest()
        || response.inventory_digest != bound.discovered_inventory_digest()
        || response.timebase_frequency != bound.facts.timebase_frequency()
        || response.binding_digest != bound.binding_digest()
        || response.operation_digest != operation_digest
        || response.receipt_digest != receipt_digest.bytes()
    {
        return Err(InventoryTransitionError::Conflict);
    }
    Ok(receipt_digest)
}

#[derive(Clone, Copy)]
struct RawRange {
    base: u64,
    bytes: u64,
}

impl RawRange {
    const EMPTY: Self = Self { base: 0, bytes: 0 };
}

#[derive(Clone, Copy)]
struct BusTranslation {
    child: u64,
    parent: u64,
    bytes: u64,
}

impl BusTranslation {
    const EMPTY: Self = Self {
        child: 0,
        parent: 0,
        bytes: 0,
    };
}

#[derive(Clone, Copy)]
struct Frame {
    id: NodeId,
    parent: NodeId,
    parent_address_cells: u8,
    parent_size_cells: u8,
    child_address_cells: u8,
    child_size_cells: u8,
    effective_interrupt_parent: u32,
    address_cells_seen: bool,
    size_cells_seen: bool,
    interrupt_cells_seen: bool,
    interrupt_parent_seen: bool,
    status_seen: bool,
    device_type_seen: bool,
    compatible_seen: bool,
    phandle_seen: bool,
    interrupt_controller_seen: bool,
    reg_seen: bool,
    interrupt_property_seen: bool,
    enabled: bool,
    is_memory_name: bool,
    is_cpu_name: bool,
    is_cpus: bool,
    timebase_frequency: Option<u64>,
    reserved_container: bool,
    under_reserved: bool,
    device_type_memory: bool,
    device_type_cpu: bool,
    interrupt_controller: bool,
    interrupt_cells: u8,
    phandle: u32,
    compatible_bits: u32,
    compatible_hash: u64,
    regs: [RawRange; MAX_REGS_PER_NODE],
    reg_count: usize,
    range_cells: [u32; MAX_RANGE_CELLS],
    range_cell_count: usize,
    ranges_present: bool,
    translations: [BusTranslation; MAX_RANGES_PER_BUS],
    translation_count: usize,
    bus_ready: bool,
    interrupt_cells_raw: [u32; MAX_INTERRUPT_CELLS],
    interrupt_cell_count: usize,
    interrupt_extended: bool,
}

impl Frame {
    const EMPTY: Self = Self {
        id: NodeId::NONE,
        parent: NodeId::NONE,
        parent_address_cells: 2,
        parent_size_cells: 1,
        child_address_cells: 2,
        child_size_cells: 1,
        effective_interrupt_parent: 0,
        address_cells_seen: false,
        size_cells_seen: false,
        interrupt_cells_seen: false,
        interrupt_parent_seen: false,
        status_seen: false,
        device_type_seen: false,
        compatible_seen: false,
        phandle_seen: false,
        interrupt_controller_seen: false,
        reg_seen: false,
        interrupt_property_seen: false,
        enabled: true,
        is_memory_name: false,
        is_cpu_name: false,
        is_cpus: false,
        timebase_frequency: None,
        reserved_container: false,
        under_reserved: false,
        device_type_memory: false,
        device_type_cpu: false,
        interrupt_controller: false,
        interrupt_cells: 0,
        phandle: 0,
        compatible_bits: 0,
        compatible_hash: 0,
        regs: [RawRange::EMPTY; MAX_REGS_PER_NODE],
        reg_count: 0,
        range_cells: [0; MAX_RANGE_CELLS],
        range_cell_count: 0,
        ranges_present: false,
        translations: [BusTranslation::EMPTY; MAX_RANGES_PER_BUS],
        translation_count: 0,
        bus_ready: false,
        interrupt_cells_raw: [0; MAX_INTERRUPT_CELLS],
        interrupt_cell_count: 0,
        interrupt_extended: false,
    };
}

pub fn parse_dtb(blob: &[u8]) -> Result<PlatformInventory, InventoryError> {
    parse_dtb_with_limits(blob, InventoryLimits::M1)
}

pub fn parse_dtb_with_limits(
    blob: &[u8],
    limits: InventoryLimits,
) -> Result<PlatformInventory, InventoryError> {
    let limits = limits.validate()?;
    let header = Header::parse(blob)?;
    let structure = blob
        .get(header.structure_start..header.structure_end)
        .ok_or(InventoryError::Truncated)?;
    let strings = blob
        .get(header.strings_start..header.strings_end)
        .ok_or(InventoryError::Truncated)?;

    let mut inventory = PlatformInventory::empty();
    parse_reservations(
        blob,
        header.reservation_start,
        header.reservation_limit,
        limits,
        &mut inventory,
    )?;

    let mut frames = [Frame::EMPTY; MAX_DEPTH];
    let mut depth = 0usize;
    let mut cursor = 0usize;
    let mut saw_end = false;
    let mut saw_root = false;
    let mut completed_root = false;

    while cursor < structure.len() {
        let token_offset = cursor;
        let token = read_be32(structure, cursor)?;
        cursor += 4;
        match token {
            FDT_BEGIN_NODE => {
                if depth == 0 {
                    if saw_root || completed_root {
                        return Err(InventoryError::InvalidStructure);
                    }
                    saw_root = true;
                }
                if depth > 0 {
                    prepare_bus(&mut frames[depth - 1])?;
                }
                if depth >= MAX_DEPTH {
                    return Err(capacity(CapacityClass::Depth, depth + 1, MAX_DEPTH));
                }
                let name = read_cstr(structure, cursor)?;
                if depth == 0 && !name.is_empty() {
                    return Err(InventoryError::InvalidStructure);
                }
                let name_end = cursor
                    .checked_add(name.len() + 1)
                    .ok_or(InventoryError::AddressOverflow)?;
                cursor = align4_zero_padding(structure, name_end)?;
                let parent = if depth == 0 {
                    Frame::EMPTY
                } else {
                    frames[depth - 1]
                };
                let mut frame = Frame::EMPTY;
                // Node identity is the offset inside the structure block.  It must not change
                // merely because a producer legally reorders the FDT blocks in the outer blob.
                frame.id = NodeId::from_structure_offset(token_offset)?;
                frame.parent = if depth == 0 { NodeId::NONE } else { parent.id };
                frame.parent_address_cells = if depth == 0 {
                    2
                } else {
                    parent.child_address_cells
                };
                frame.parent_size_cells = if depth == 0 {
                    1
                } else {
                    parent.child_size_cells
                };
                frame.effective_interrupt_parent = parent.effective_interrupt_parent;
                frame.under_reserved = parent.under_reserved || parent.reserved_container;
                frame.is_memory_name = name == "memory" || name.starts_with("memory@");
                frame.is_cpu_name = name == "cpu" || name.starts_with("cpu@");
                frame.is_cpus = depth == 1 && name == "cpus";
                frame.reserved_container = name == "reserved-memory";
                frames[depth] = frame;
                depth += 1;
            }
            FDT_END_NODE => {
                if depth == 0 {
                    return Err(InventoryError::InvalidStructure);
                }
                finalize_node(&frames, depth, limits, &mut inventory)?;
                depth -= 1;
                if depth == 0 {
                    completed_root = true;
                }
            }
            FDT_PROP => {
                if depth == 0 {
                    return Err(InventoryError::InvalidStructure);
                }
                let length = read_be32(structure, cursor)? as usize;
                let name_offset = read_be32(structure, cursor + 4)? as usize;
                cursor += 8;
                let end = cursor
                    .checked_add(length)
                    .ok_or(InventoryError::AddressOverflow)?;
                let value = structure
                    .get(cursor..end)
                    .ok_or(InventoryError::Truncated)?;
                let name = read_cstr(strings, name_offset)?;
                apply_property(&mut frames[depth - 1], name, value)?;
                cursor = align4(end)?;
                if cursor > structure.len() {
                    return Err(InventoryError::Truncated);
                }
            }
            FDT_NOP => {
                if completed_root {
                    return Err(InventoryError::InvalidStructure);
                }
            }
            FDT_END => {
                if depth != 0 || !saw_root || !completed_root {
                    return Err(InventoryError::InvalidStructure);
                }
                saw_end = true;
                if cursor != structure.len() {
                    return Err(InventoryError::InvalidStructure);
                }
                break;
            }
            _ => return Err(InventoryError::InvalidStructure),
        }
    }
    if !saw_end || !saw_root || !completed_root {
        return Err(InventoryError::InvalidStructure);
    }
    inventory.validate()?;
    Ok(inventory)
}

#[derive(Clone, Copy)]
struct Header {
    reservation_start: usize,
    reservation_limit: usize,
    structure_start: usize,
    structure_end: usize,
    strings_start: usize,
    strings_end: usize,
}

impl Header {
    fn parse(blob: &[u8]) -> Result<Self, InventoryError> {
        if blob.len() < FDT_HEADER_BYTES || read_be32(blob, 0)? != FDT_MAGIC {
            return Err(InventoryError::InvalidHeader);
        }
        let total = read_be32(blob, 4)? as usize;
        let structure_start = read_be32(blob, 8)? as usize;
        let strings_start = read_be32(blob, 12)? as usize;
        let reservation_start = read_be32(blob, 16)? as usize;
        let version = read_be32(blob, 20)?;
        let last_compatible_version = read_be32(blob, 24)?;
        let structure_bytes = read_be32(blob, 36)? as usize;
        let strings_bytes = read_be32(blob, 32)? as usize;
        if version < 17
            || last_compatible_version > 17
            || last_compatible_version > version
            || total < FDT_HEADER_BYTES
            || total > blob.len()
        {
            return Err(InventoryError::InvalidHeader);
        }
        let structure_end = structure_start
            .checked_add(structure_bytes)
            .ok_or(InventoryError::AddressOverflow)?;
        let strings_end = strings_start
            .checked_add(strings_bytes)
            .ok_or(InventoryError::AddressOverflow)?;
        if reservation_start < FDT_HEADER_BYTES
            || reservation_start % 8 != 0
            || structure_start < FDT_HEADER_BYTES
            || structure_start % 4 != 0
            || strings_start < FDT_HEADER_BYTES
            || reservation_start >= total
            || structure_start >= total
            || strings_start >= total
            || structure_bytes == 0
            || structure_end > total
            || strings_end > total
            || intervals_overlap(structure_start, structure_end, strings_start, strings_end)
            || (structure_start <= reservation_start && reservation_start < structure_end)
            || (strings_start <= reservation_start && reservation_start < strings_end)
        {
            return Err(InventoryError::InvalidHeader);
        }
        let reservation_limit = [structure_start, strings_start, total]
            .into_iter()
            .filter(|start| *start > reservation_start)
            .min()
            .ok_or(InventoryError::InvalidHeader)?;
        Ok(Self {
            reservation_start,
            reservation_limit,
            structure_start,
            structure_end,
            strings_start,
            strings_end,
        })
    }
}

fn parse_reservations(
    blob: &[u8],
    mut cursor: usize,
    end: usize,
    limits: InventoryLimits,
    inventory: &mut PlatformInventory,
) -> Result<(), InventoryError> {
    loop {
        if cursor.checked_add(16).is_none_or(|next| next > end) {
            return Err(InventoryError::InvalidHeader);
        }
        let base = read_be64(blob, cursor)?;
        let bytes = read_be64(blob, cursor + 8)?;
        cursor = cursor
            .checked_add(16)
            .ok_or(InventoryError::AddressOverflow)?;
        if base == 0 && bytes == 0 {
            return Ok(());
        }
        if bytes == 0 || base.checked_add(bytes).is_none() {
            return Err(InventoryError::InvalidRange);
        }
        let range = ResourceRange {
            node: NodeId::HEADER_RESERVATION,
            kind: RangeKind::FirmwareReservation,
            enabled: true,
            base,
            bytes,
        };
        for existing in inventory.ranges() {
            if existing.kind == RangeKind::FirmwareReservation && overlaps(*existing, range)? {
                return Err(InventoryError::InvalidRange);
            }
        }
        inventory.push_range(limits, range)?;
    }
}

fn apply_property(frame: &mut Frame, name: &str, value: &[u8]) -> Result<(), InventoryError> {
    if frame.bus_ready {
        return Err(InventoryError::InvalidStructure);
    }
    match name {
        "timebase-frequency" if frame.is_cpus => {
            if value.len() != 4 || frame.timebase_frequency.is_some() {
                return Err(InventoryError::InvalidCells);
            }
            let frequency = u64::from(read_be32(value, 0)?);
            if frequency == 0 {
                return Err(InventoryError::InvalidCells);
            }
            frame.timebase_frequency = Some(frequency);
        }
        "#address-cells" => {
            if value.len() != 4 || frame.address_cells_seen {
                return Err(InventoryError::InvalidCells);
            }
            frame.child_address_cells = checked_cells(read_be32(value, 0)?)?;
            frame.address_cells_seen = true;
        }
        "#size-cells" => {
            if value.len() != 4 || frame.size_cells_seen {
                return Err(InventoryError::InvalidCells);
            }
            frame.child_size_cells = checked_cells(read_be32(value, 0)?)?;
            frame.size_cells_seen = true;
        }
        "#interrupt-cells" => {
            if value.len() != 4 || frame.interrupt_cells_seen {
                return Err(InventoryError::InvalidCells);
            }
            let cells = read_be32(value, 0)?;
            if cells == 0 || cells > MAX_INTERRUPT_CELLS as u32 {
                return Err(InventoryError::InvalidCells);
            }
            frame.interrupt_cells = cells as u8;
            frame.interrupt_cells_seen = true;
        }
        "status" => {
            if frame.status_seen || value.last() != Some(&0) {
                return Err(InventoryError::InvalidStructure);
            }
            let status = read_cstr(value, 0)?;
            if status.len() + 1 != value.len() {
                return Err(InventoryError::InvalidStructure);
            }
            frame.enabled = status == "okay" || status == "ok";
            frame.status_seen = true;
        }
        "device_type" => {
            if frame.device_type_seen || value.last() != Some(&0) {
                return Err(InventoryError::InvalidStructure);
            }
            let device_type = read_cstr(value, 0)?;
            if device_type.len() + 1 != value.len() {
                return Err(InventoryError::InvalidStructure);
            }
            frame.device_type_memory = device_type == "memory";
            frame.device_type_cpu = device_type == "cpu";
            frame.device_type_seen = true;
        }
        "compatible" => {
            if frame.compatible_seen || value.is_empty() || value.last() != Some(&0) {
                return Err(InventoryError::InvalidStructure);
            }
            frame.compatible_hash = fnv1a64(value);
            for candidate in value[..value.len() - 1].split(|byte| *byte == 0) {
                if candidate.is_empty() {
                    return Err(InventoryError::InvalidStructure);
                }
                frame.compatible_bits |= match candidate {
                    b"virtio,mmio" => COMPAT_VIRTIO_MMIO,
                    b"ns16550a" => COMPAT_UART,
                    b"sifive,plic-1.0.0" | b"riscv,plic0" => COMPAT_PLIC,
                    b"sifive,clint0" | b"riscv,clint0" => COMPAT_CLINT,
                    b"riscv,cpu-intc" => COMPAT_CPU_INTC,
                    _ => 0,
                };
            }
            frame.compatible_seen = true;
        }
        "phandle" | "linux,phandle" => {
            if value.len() != 4 || frame.phandle_seen {
                return Err(InventoryError::InvalidStructure);
            }
            let phandle = read_be32(value, 0)?;
            if phandle == 0 {
                return Err(InventoryError::InvalidStructure);
            }
            frame.phandle = phandle;
            frame.phandle_seen = true;
        }
        "interrupt-parent" => {
            if value.len() != 4 || frame.interrupt_parent_seen {
                return Err(InventoryError::InvalidInterruptSpecifier);
            }
            let parent = read_be32(value, 0)?;
            if parent == 0 {
                return Err(InventoryError::InvalidInterruptSpecifier);
            }
            frame.effective_interrupt_parent = parent;
            frame.interrupt_parent_seen = true;
        }
        "interrupt-controller" => {
            if !value.is_empty() || frame.interrupt_controller_seen {
                return Err(InventoryError::InvalidInterruptSpecifier);
            }
            frame.interrupt_controller = true;
            frame.interrupt_controller_seen = true;
        }
        "reg" => {
            if frame.reg_seen {
                return Err(InventoryError::InvalidRange);
            }
            parse_reg_property(frame, value)?;
            frame.reg_seen = true;
        }
        "ranges" => {
            if frame.ranges_present {
                return Err(InventoryError::InvalidRange);
            }
            frame.ranges_present = true;
            if value.len() % 4 != 0 {
                return Err(InventoryError::InvalidRange);
            }
            let count = value.len() / 4;
            if count > MAX_RANGE_CELLS {
                return Err(capacity(CapacityClass::RangeCells, count, MAX_RANGE_CELLS));
            }
            for index in 0..count {
                frame.range_cells[index] = read_be32(value, index * 4)?;
            }
            frame.range_cell_count = count;
        }
        "interrupts" => {
            parse_interrupt_property(frame, value, false)?;
            frame.interrupt_property_seen = true;
        }
        "interrupts-extended" => {
            parse_interrupt_property(frame, value, true)?;
            frame.interrupt_property_seen = true;
        }
        _ => {}
    }
    Ok(())
}

fn checked_cells(raw: u32) -> Result<u8, InventoryError> {
    if raw > 4 {
        return Err(InventoryError::InvalidCells);
    }
    Ok(raw as u8)
}

fn parse_reg_property(frame: &mut Frame, value: &[u8]) -> Result<(), InventoryError> {
    let address_cells = frame.parent_address_cells as usize;
    let size_cells = frame.parent_size_cells as usize;
    let tuple_cells = address_cells
        .checked_add(size_cells)
        .ok_or(InventoryError::AddressOverflow)?;
    if tuple_cells == 0
        || value.is_empty()
        || value.len() % 4 != 0
        || value.len() / 4 % tuple_cells != 0
    {
        return Err(InventoryError::InvalidRange);
    }
    let tuple_count = value.len() / 4 / tuple_cells;
    if tuple_count > MAX_REGS_PER_NODE {
        return Err(capacity(
            CapacityClass::NodeReg,
            tuple_count,
            MAX_REGS_PER_NODE,
        ));
    }
    for tuple in 0..tuple_count {
        let cell = tuple * tuple_cells;
        frame.regs[tuple] = RawRange {
            base: read_cells_from_bytes(value, cell, address_cells)?,
            bytes: read_cells_from_bytes(value, cell + address_cells, size_cells)?,
        };
    }
    frame.reg_count = tuple_count;
    Ok(())
}

fn parse_interrupt_property(
    frame: &mut Frame,
    value: &[u8],
    extended: bool,
) -> Result<(), InventoryError> {
    if frame.interrupt_property_seen || value.len() % 4 != 0 {
        return Err(InventoryError::InvalidInterruptSpecifier);
    }
    let count = value.len() / 4;
    if count == 0 {
        return Err(InventoryError::InvalidInterruptSpecifier);
    }
    if count > MAX_INTERRUPT_CELLS {
        return Err(capacity(
            CapacityClass::InterruptCells,
            count,
            MAX_INTERRUPT_CELLS,
        ));
    }
    for index in 0..count {
        frame.interrupt_cells_raw[index] = read_be32(value, index * 4)?;
    }
    frame.interrupt_cell_count = count;
    frame.interrupt_extended = extended;
    Ok(())
}

fn prepare_bus(frame: &mut Frame) -> Result<(), InventoryError> {
    if frame.bus_ready {
        return Ok(());
    }
    frame.bus_ready = true;
    if !frame.ranges_present || frame.range_cell_count == 0 {
        return Ok(());
    }
    let child_cells = frame.child_address_cells as usize;
    let parent_cells = frame.parent_address_cells as usize;
    let size_cells = frame.child_size_cells as usize;
    let tuple_cells = child_cells
        .checked_add(parent_cells)
        .and_then(|value| value.checked_add(size_cells))
        .ok_or(InventoryError::AddressOverflow)?;
    if tuple_cells == 0 || frame.range_cell_count % tuple_cells != 0 {
        return Err(InventoryError::InvalidRange);
    }
    let tuples = frame.range_cell_count / tuple_cells;
    if tuples > MAX_RANGES_PER_BUS {
        return Err(capacity(
            CapacityClass::BusRange,
            tuples,
            MAX_RANGES_PER_BUS,
        ));
    }
    for tuple in 0..tuples {
        let cell = tuple * tuple_cells;
        let child = read_cells(&frame.range_cells, cell, child_cells)?;
        let parent = read_cells(&frame.range_cells, cell + child_cells, parent_cells)?;
        let bytes = read_cells(
            &frame.range_cells,
            cell + child_cells + parent_cells,
            size_cells,
        )?;
        if bytes == 0 || child.checked_add(bytes).is_none() || parent.checked_add(bytes).is_none() {
            return Err(InventoryError::InvalidRange);
        }
        frame.translations[tuple] = BusTranslation {
            child,
            parent,
            bytes,
        };
    }
    frame.translation_count = tuples;
    for index in 0..tuples {
        let left = frame.translations[index];
        let left_end = left
            .child
            .checked_add(left.bytes)
            .ok_or(InventoryError::AddressOverflow)?;
        for right in &frame.translations[index + 1..tuples] {
            let right_end = right
                .child
                .checked_add(right.bytes)
                .ok_or(InventoryError::AddressOverflow)?;
            if left.child < right_end && right.child < left_end {
                return Err(InventoryError::InvalidRange);
            }
        }
    }
    Ok(())
}

fn finalize_node(
    frames: &[Frame; MAX_DEPTH],
    depth: usize,
    limits: InventoryLimits,
    inventory: &mut PlatformInventory,
) -> Result<(), InventoryError> {
    let frame = frames[depth - 1];
    if let Some(frequency) = frame.timebase_frequency {
        if inventory.timebase_frequency.replace(frequency).is_some() {
            return Err(InventoryError::InvalidStructure);
        }
    }
    let kind = classify(frame);
    inventory.push_node(
        limits,
        ResourceNode {
            id: frame.id,
            parent: frame.parent,
            kind,
            enabled: frame.enabled,
            compatible_hash: frame.compatible_hash,
            phandle: frame.phandle,
            interrupt_cells: frame.interrupt_cells,
        },
    )?;

    if kind == ResourceKind::Hart {
        if frame.reg_count == 0 {
            return Err(InventoryError::InvalidRange);
        }
        inventory.push_hart(
            limits,
            HartResource {
                node: frame.id,
                hart_id: frame.regs[0].base,
                enabled: frame.enabled,
            },
        )?;
    } else {
        let range_kind = match kind {
            ResourceKind::Ram => RangeKind::Ram,
            ResourceKind::ReservedRam => RangeKind::ReservedRam,
            _ => RangeKind::Mmio,
        };
        for raw in &frame.regs[..frame.reg_count] {
            if raw.bytes == 0 {
                return Err(InventoryError::InvalidRange);
            }
            let base = translate(frames, depth.saturating_sub(2), raw.base, raw.bytes)?;
            inventory.push_range(
                limits,
                ResourceRange {
                    node: frame.id,
                    kind: range_kind,
                    enabled: frame.enabled,
                    base,
                    bytes: raw.bytes,
                },
            )?;
        }
    }

    if frame.interrupt_cell_count != 0 {
        if !frame.interrupt_extended && frame.effective_interrupt_parent == 0 {
            return Err(InventoryError::UnknownInterruptParent);
        }
        let mut cells = [0u32; MAX_INTERRUPT_CELLS];
        cells[..frame.interrupt_cell_count]
            .copy_from_slice(&frame.interrupt_cells_raw[..frame.interrupt_cell_count]);
        inventory.push_interrupt(
            limits,
            InterruptProperty {
                node: frame.id,
                parent_phandle: frame.effective_interrupt_parent,
                extended: frame.interrupt_extended,
                cell_count: frame.interrupt_cell_count as u8,
                cells,
            },
        )?;
    }
    Ok(())
}

fn classify(frame: Frame) -> ResourceKind {
    if frame.device_type_memory || frame.is_memory_name {
        ResourceKind::Ram
    } else if frame.device_type_cpu || frame.is_cpu_name {
        ResourceKind::Hart
    } else if frame.under_reserved && frame.reg_count != 0 {
        ResourceKind::ReservedRam
    } else if frame.compatible_bits & COMPAT_VIRTIO_MMIO != 0 {
        ResourceKind::VirtioMmioTransport
    } else if frame.compatible_bits & COMPAT_UART != 0 {
        ResourceKind::Uart
    } else if frame.interrupt_controller
        || frame.compatible_bits & (COMPAT_PLIC | COMPAT_CPU_INTC) != 0
    {
        ResourceKind::InterruptController
    } else if frame.compatible_bits & COMPAT_CLINT != 0 {
        ResourceKind::TimerIpi
    } else if frame.reg_count != 0 {
        ResourceKind::MmioOther
    } else {
        ResourceKind::Empty
    }
}

fn translate(
    frames: &[Frame; MAX_DEPTH],
    mut parent_index: usize,
    mut base: u64,
    bytes: u64,
) -> Result<u64, InventoryError> {
    if !frames[parent_index].id.is_present() {
        return Ok(base);
    }
    loop {
        let bus = frames[parent_index];
        if parent_index == 0 {
            return Ok(base);
        }
        if !bus.ranges_present {
            return Err(InventoryError::MissingBusTranslation);
        }
        if bus.translation_count != 0 {
            let end = base
                .checked_add(bytes)
                .ok_or(InventoryError::AddressOverflow)?;
            let mapping = bus.translations[..bus.translation_count]
                .iter()
                .find(|mapping| {
                    mapping.child <= base
                        && mapping
                            .child
                            .checked_add(mapping.bytes)
                            .is_some_and(|limit| end <= limit)
                })
                .ok_or(InventoryError::RangeOutsideBusWindow)?;
            base = mapping
                .parent
                .checked_add(base - mapping.child)
                .ok_or(InventoryError::AddressOverflow)?;
        }
        parent_index -= 1;
    }
}

fn overlaps(left: ResourceRange, right: ResourceRange) -> Result<bool, InventoryError> {
    Ok(left.base < right.end()? && right.base < left.end()?)
}

fn reservation_covered_by_ram(
    ranges: &[ResourceRange],
    start: u64,
    end: u64,
) -> Result<bool, InventoryError> {
    let mut cursor = start;
    while cursor < end {
        let mut covered_until = cursor;
        for candidate in ranges
            .iter()
            .filter(|range| range.kind == RangeKind::Ram && range.enabled && range.base <= cursor)
        {
            let candidate_end = candidate.end()?;
            if cursor < candidate_end {
                covered_until = covered_until.max(candidate_end);
            }
        }
        if covered_until == cursor {
            return Ok(false);
        }
        cursor = covered_until.min(end);
    }
    Ok(true)
}

fn intervals_overlap(
    left_start: usize,
    left_end: usize,
    right_start: usize,
    right_end: usize,
) -> bool {
    left_start < right_end && right_start < left_end
}

fn capacity(class: CapacityClass, required: usize, ceiling: usize) -> InventoryError {
    InventoryError::ResourceBudgetExceeded {
        class,
        required,
        ceiling,
    }
}

fn read_cells_from_bytes(
    bytes: &[u8],
    start_cell: usize,
    count: usize,
) -> Result<u64, InventoryError> {
    if count > 2 {
        for cell in 0..count - 2 {
            if read_be32(bytes, (start_cell + cell) * 4)? != 0 {
                return Err(InventoryError::InvalidCells);
            }
        }
    }
    let first = start_cell + count.saturating_sub(2);
    let mut value = 0u64;
    for cell in first..start_cell + count {
        value = (value << 32) | read_be32(bytes, cell * 4)? as u64;
    }
    Ok(value)
}

fn read_cells(cells: &[u32], start: usize, count: usize) -> Result<u64, InventoryError> {
    if count > 2 {
        for cell in 0..count - 2 {
            if *cells.get(start + cell).ok_or(InventoryError::Truncated)? != 0 {
                return Err(InventoryError::InvalidCells);
            }
        }
    }
    let first = start + count.saturating_sub(2);
    let mut value = 0u64;
    for cell in first..start + count {
        value = (value << 32) | *cells.get(cell).ok_or(InventoryError::Truncated)? as u64;
    }
    Ok(value)
}

fn read_be32(bytes: &[u8], offset: usize) -> Result<u32, InventoryError> {
    let value = bytes
        .get(offset..offset + 4)
        .ok_or(InventoryError::Truncated)?;
    Ok(u32::from_be_bytes([value[0], value[1], value[2], value[3]]))
}

fn read_be64(bytes: &[u8], offset: usize) -> Result<u64, InventoryError> {
    let high = read_be32(bytes, offset)? as u64;
    let low = read_be32(bytes, offset + 4)? as u64;
    Ok((high << 32) | low)
}

fn read_cstr(bytes: &[u8], offset: usize) -> Result<&str, InventoryError> {
    let tail = bytes.get(offset..).ok_or(InventoryError::Truncated)?;
    let length = tail
        .iter()
        .position(|byte| *byte == 0)
        .ok_or(InventoryError::Truncated)?;
    core::str::from_utf8(&tail[..length]).map_err(|_| InventoryError::InvalidStructure)
}

fn align4(value: usize) -> Result<usize, InventoryError> {
    value
        .checked_add(3)
        .map(|aligned| aligned & !3)
        .ok_or(InventoryError::AddressOverflow)
}

fn align4_zero_padding(bytes: &[u8], value: usize) -> Result<usize, InventoryError> {
    let aligned = align4(value)?;
    let padding = bytes.get(value..aligned).ok_or(InventoryError::Truncated)?;
    if padding.iter().any(|byte| *byte != 0) {
        return Err(InventoryError::InvalidStructure);
    }
    Ok(aligned)
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(target_arch = "riscv64")]
mod runtime {
    use super::*;
    use core::cell::UnsafeCell;

    use crate::boot_store::{BootSourceLeaseAuthority, BootSourcePresentation};
    use shared::device_gateway::WorkspaceResourceIdentity;

    const LOCAL_SOURCE_COUNT: usize = 2;

    fn physical_slot_for_workspace(workspace: WorkspaceResourceIdentity) -> Option<usize> {
        if workspace.generation() != shared::boot_kernel::QEMU_VIRT_BOOT_WORKSPACE_GENERATION {
            return None;
        }
        let index = usize::try_from(workspace.slot()).ok()?;
        (index < shared::boot_kernel::QEMU_VIRT_BOOT_VMIDS.len()).then_some(index)
    }

    fn presentation_matches_request(
        presentation: BootSourcePresentation,
        request: BootGenerationBindingRequest,
    ) -> bool {
        let lease = presentation.lease();
        lease.boot_attempt() == request.boot_attempt
            && lease.physical_slot_generation() == request.physical_slot_generation
            && lease.source_lease_epoch() == request.source_lease_epoch
            && lease.bundle_digest() == request.bundle_digest
            && lease.m1_local_source() == request.m1_local_source
            && presentation.machine_policy_digest() == request.machine_policy_digest
            && presentation.block_resource_digest() == request.block_resource_digest
            && lease.bundle_bytes() == request.bundle_bytes
            && presentation.generation_sequence() == request.generation_sequence
            && presentation.trust_policy_epoch() == request.trust_policy_epoch
    }

    struct InventorySlot {
        authorities: [InventoryAuthorityState; LOCAL_SOURCE_COUNT],
        presentations: [Option<BootSourcePresentation>; LOCAL_SOURCE_COUNT],
        m1_enrolled: bool,
        inventory: PlatformInventory,
    }

    impl InventorySlot {
        const fn empty() -> Self {
            Self {
                authorities: [InventoryAuthorityState::empty(); LOCAL_SOURCE_COUNT],
                presentations: [None; LOCAL_SOURCE_COUNT],
                m1_enrolled: false,
                inventory: PlatformInventory::empty(),
            }
        }
    }

    struct InventoryCell(UnsafeCell<InventorySlot>);

    // SAFETY: the init/decision hart is the sole writer before secondary bring-up. Discovery is
    // a reversible authority phase: the same recorded hart may later bind one exact generation.
    unsafe impl Sync for InventoryCell {}

    static INVENTORY: InventoryCell = InventoryCell(UnsafeCell::new(InventorySlot::empty()));

    pub fn discover_from_ptr(addr: usize) -> Result<&'static PlatformInventory, InventoryError> {
        // SAFETY: caller is the init hart before secondary bring-up.
        let slot = INVENTORY.0.get();
        let writer_hart = crate::context::this_hart();
        if writer_hart != crate::mp::init_hart_id() {
            return Err(InventoryError::InvalidStructure);
        }
        // SAFETY: the decision hart is the only writer. The immutable inventory and mutable
        // transition authority are disjoint fields so later phase changes never create an
        // overlapping `&mut` with the published inventory reference.
        let authorities = unsafe { &mut (*slot).authorities };
        if authorities[0].is_visible() {
            return Ok(unsafe { &(*slot).inventory });
        }
        if let SlotState::DiscoveryFailed(error) = authorities[0].state {
            return Err(error);
        }
        if matches!(authorities[0].state, SlotState::GenerationFailed(_)) {
            return Err(InventoryError::GenerationFailed);
        }
        let result = read_blob(addr).and_then(parse_dtb);
        match result {
            Ok(inventory) => {
                // SAFETY: no reference to the inventory has been published while state is Empty.
                unsafe { (*slot).inventory = inventory };
                for authority in authorities.iter_mut() {
                    authority
                        .record_discovered(writer_hart)
                        .map_err(|_| InventoryError::InvalidStructure)?;
                }
                Ok(unsafe { &(*slot).inventory })
            }
            Err(error) => {
                for authority in authorities.iter_mut() {
                    authority.fail(error);
                }
                Err(error)
            }
        }
    }

    pub fn discovered() -> Option<&'static PlatformInventory> {
        // SAFETY: after publication, only the disjoint transition authority may change.
        let slot = unsafe { &*INVENTORY.0.get() };
        slot.authorities[0].is_visible().then_some(&slot.inventory)
    }

    pub(crate) fn enroll_m1_sources(
        source: &BootSourceLeaseAuthority,
    ) -> Result<(), InventoryTransitionError> {
        let slot = INVENTORY.0.get();
        // SAFETY: the recorded decision hart is the only transition writer.
        let authorities = unsafe { &mut (*slot).authorities };
        let retained_presentations = unsafe { &mut (*slot).presentations };
        let m1_enrolled = unsafe { &mut (*slot).m1_enrolled };
        let caller_hart = crate::context::this_hart();
        if caller_hart != crate::mp::init_hart_id() {
            return Err(InventoryTransitionError::WrongHart);
        }
        if *m1_enrolled
            || authorities.iter().any(|authority| {
                !matches!(authority.state, SlotState::Discovered)
                    || authority.transition_sequence != 1
                    || authority.writer_hart != caller_hart
            })
        {
            return Err(InventoryTransitionError::WrongState);
        }
        let seal = source
            .current_m1_source()
            .ok_or(InventoryTransitionError::InvalidRequest)?;
        let presentations = seal
            .local_presentations()
            .map_err(|_| InventoryTransitionError::InvalidRequest)?;
        for (index, presentation) in presentations.iter().copied().enumerate() {
            let Some(identity) = presentation.lease().m1_local_source() else {
                return Err(InventoryTransitionError::InvalidRequest);
            };
            if identity.is_system() != (index == 0)
                || identity.boot_attempt() != presentations[0].lease().boot_attempt()
                || identity.source_lease_epoch() != presentations[0].lease().source_lease_epoch()
                || presentation.generation_sequence() == 0
                || presentation.trust_policy_epoch() == 0
                || digest_is_zero(&presentation.machine_policy_digest())
                || digest_is_zero(&presentation.block_resource_digest())
            {
                return Err(InventoryTransitionError::InvalidRequest);
            }
        }
        *retained_presentations = [Some(presentations[0]), Some(presentations[1])];
        *m1_enrolled = true;
        Ok(())
    }

    fn authority_index_for_workspace(
        presentations: &[Option<BootSourcePresentation>; LOCAL_SOURCE_COUNT],
        m1_enrolled: bool,
        workspace: WorkspaceResourceIdentity,
    ) -> Option<usize> {
        let index = physical_slot_for_workspace(workspace)?;
        if m1_enrolled {
            let presentation = presentations[index]?;
            let identity = presentation.lease().m1_local_source()?;
            (identity.is_system() == (index == 0)).then_some(index)
        } else if index == 0 {
            Some(0)
        } else {
            None
        }
    }

    pub(crate) fn frozen_receipt(
        workspace: WorkspaceResourceIdentity,
    ) -> Option<InventoryFrozenReceipt> {
        let slot = INVENTORY.0.get();
        let presentations = unsafe { &(*slot).presentations };
        let m1_enrolled = unsafe { (*slot).m1_enrolled };
        let authorities = unsafe { &(*slot).authorities };
        let index = authority_index_for_workspace(presentations, m1_enrolled, workspace)?;
        authorities[index].frozen_receipt().filter(|receipt| {
            receipt
                .bound()
                .m1_local_source()
                .map_or(index == 0, |identity| identity.is_system() == (index == 0))
        })
    }

    pub(crate) fn discovered_binding_facts(
        workspace: WorkspaceResourceIdentity,
    ) -> Result<([u8; 32], u64, u64), InventoryTransitionError> {
        let slot = INVENTORY.0.get();
        let inventory_digest = unsafe { (&(*slot).inventory).canonical_digest() };
        let presentations = unsafe { &(*slot).presentations };
        let m1_enrolled = unsafe { (*slot).m1_enrolled };
        let authorities = unsafe { &(*slot).authorities };
        let index = authority_index_for_workspace(presentations, m1_enrolled, workspace)
            .ok_or(InventoryTransitionError::InvalidRequest)?;
        let authority = &authorities[index];
        let transition_sequence =
            authority.discovered_transition_sequence(crate::context::this_hart())?;
        let frequency = unsafe { (&(*slot).inventory).timebase_frequency() }
            .ok_or(InventoryTransitionError::InvalidRequest)?;
        Ok((inventory_digest, transition_sequence, frequency))
    }

    pub(crate) fn bind_boot_generation(
        request: BootGenerationBindingRequest,
    ) -> Result<InventoryBoundReceipt, InventoryTransitionError> {
        let slot = INVENTORY.0.get();
        // SAFETY: the inventory is immutable after discovery and the recorded decision hart is
        // the sole transition writer. Avoid taking `&mut InventorySlot`, which would overlap the
        // published `&PlatformInventory`.
        let inventory = unsafe { &(*slot).inventory };
        let actual_inventory_digest = inventory.canonical_digest();
        let actual_timebase_frequency = inventory.timebase_frequency();
        let authorities = unsafe { &mut (*slot).authorities };
        let presentations = unsafe { &(*slot).presentations };
        let m1_enrolled = unsafe { (*slot).m1_enrolled };
        let index = if let Some(identity) = request.m1_local_source {
            if !m1_enrolled {
                return Err(InventoryTransitionError::InvalidRequest);
            }
            presentations
                .iter()
                .position(|presentation| {
                    presentation.is_some_and(|registered| {
                        presentation_matches_request(registered, request)
                            && registered.lease().m1_local_source() == Some(identity)
                    })
                })
                .ok_or(InventoryTransitionError::InvalidRequest)?
        } else {
            if m1_enrolled {
                return Err(InventoryTransitionError::InvalidRequest);
            }
            0
        };
        let authority = &mut authorities[index];
        authority.bind_boot_generation(
            request,
            actual_inventory_digest,
            actual_timebase_frequency,
            crate::context::this_hart(),
        )
    }

    pub(crate) fn terminal_sequence(
        bound: InventoryBoundReceipt,
    ) -> Result<u64, InventoryTransitionError> {
        let slot = INVENTORY.0.get();
        let authorities = unsafe { &mut (*slot).authorities };
        let presentations = unsafe { &(*slot).presentations };
        let m1_enrolled = unsafe { (*slot).m1_enrolled };
        let index = authority_index_for_bound(presentations, m1_enrolled, bound)?;
        let authority = &mut authorities[index];
        authority.terminal_sequence(bound, crate::context::this_hart())
    }

    pub(crate) fn preflight_frozen(
        bound: InventoryBoundReceipt,
        source_release: BootBundleSourceReleaseReceipt,
        response: BootPrivateHandoffParts,
    ) -> Result<PreparedInventoryFrozen, InventoryTransitionError> {
        let slot = INVENTORY.0.get();
        let authorities = unsafe { &mut (*slot).authorities };
        let presentations = unsafe { &(*slot).presentations };
        let m1_enrolled = unsafe { (*slot).m1_enrolled };
        let index = authority_index_for_bound(presentations, m1_enrolled, bound)?;
        let authority = &mut authorities[index];
        authority.preflight_frozen(bound, source_release, response, crate::context::this_hart())
    }

    pub(crate) fn commit_frozen(prepared: PreparedInventoryFrozen) -> InventoryFrozenReceipt {
        let slot = INVENTORY.0.get();
        let authorities = unsafe { &mut (*slot).authorities };
        let presentations = unsafe { &(*slot).presentations };
        let m1_enrolled = unsafe { (*slot).m1_enrolled };
        let index = authority_index_for_bound(presentations, m1_enrolled, prepared.receipt.bound)
            .expect("prepared frozen receipt identifies an enrolled inventory authority");
        let authority = &mut authorities[index];
        authority.commit_frozen(prepared)
    }

    pub(crate) fn preflight_failed(
        bound: InventoryBoundReceipt,
        source_rollback: BootBundleSourceRollbackReceipt,
        response: BootPrivateHandoffParts,
    ) -> Result<PreparedInventoryFailed, InventoryTransitionError> {
        let slot = INVENTORY.0.get();
        let authorities = unsafe { &mut (*slot).authorities };
        let presentations = unsafe { &(*slot).presentations };
        let m1_enrolled = unsafe { (*slot).m1_enrolled };
        let index = authority_index_for_bound(presentations, m1_enrolled, bound)?;
        let authority = &mut authorities[index];
        authority.preflight_failed(
            bound,
            source_rollback,
            response,
            crate::context::this_hart(),
        )
    }

    pub(crate) fn commit_failed(prepared: PreparedInventoryFailed) -> InventoryFailedReceipt {
        let slot = INVENTORY.0.get();
        let authorities = unsafe { &mut (*slot).authorities };
        let presentations = unsafe { &(*slot).presentations };
        let m1_enrolled = unsafe { (*slot).m1_enrolled };
        let index = authority_index_for_bound(presentations, m1_enrolled, prepared.receipt.bound)
            .expect("prepared failed receipt identifies an enrolled inventory authority");
        let authority = &mut authorities[index];
        authority.commit_failed(prepared)
    }

    fn authority_index_for_bound(
        presentations: &[Option<BootSourcePresentation>; LOCAL_SOURCE_COUNT],
        m1_enrolled: bool,
        bound: InventoryBoundReceipt,
    ) -> Result<usize, InventoryTransitionError> {
        match bound.m1_local_source() {
            Some(identity) => {
                if !m1_enrolled {
                    return Err(InventoryTransitionError::InvalidRequest);
                }
                presentations
                    .iter()
                    .position(|presentation| {
                        presentation.is_some_and(|presentation| {
                            presentation.lease().m1_local_source() == Some(identity)
                        })
                    })
                    .ok_or(InventoryTransitionError::InvalidRequest)
            }
            None if !m1_enrolled => Ok(0),
            None => Err(InventoryTransitionError::InvalidRequest),
        }
    }

    fn read_blob(addr: usize) -> Result<&'static [u8], InventoryError> {
        if addr == 0 {
            return Err(InventoryError::InvalidHeader);
        }
        // SAFETY: firmware supplies the DTB pointer.  We first read the fixed header, then bound
        // the full slice by the profile ceiling before the pure parser validates every offset.
        let header = unsafe { core::slice::from_raw_parts(addr as *const u8, FDT_HEADER_BYTES) };
        if read_be32(header, 0)? != FDT_MAGIC {
            return Err(InventoryError::InvalidHeader);
        }
        let bytes = read_be32(header, 4)? as usize;
        if !(FDT_HEADER_BYTES..=MAX_DTB_BYTES).contains(&bytes) {
            return Err(capacity(CapacityClass::BlobBytes, bytes, MAX_DTB_BYTES));
        }
        Ok(unsafe { core::slice::from_raw_parts(addr as *const u8, bytes) })
    }
}

#[cfg(target_arch = "riscv64")]
pub use runtime::discover_from_ptr;

#[cfg(target_arch = "riscv64")]
pub(crate) use runtime::{
    bind_boot_generation, commit_failed, commit_frozen, discovered_binding_facts,
    enroll_m1_sources, frozen_receipt, preflight_failed, preflight_frozen, terminal_sequence,
};

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;

    use super::*;
    use std::string::{String, ToString};
    use std::vec;
    use std::vec::Vec;

    struct DtbBuilder {
        structure: Vec<u8>,
        strings: Vec<u8>,
        names: Vec<(String, u32)>,
        reservations: Vec<(u64, u64)>,
    }

    impl DtbBuilder {
        fn new() -> Self {
            Self {
                structure: Vec::new(),
                strings: Vec::new(),
                names: Vec::new(),
                reservations: Vec::new(),
            }
        }

        fn reserve(&mut self, base: u64, bytes: u64) {
            self.reservations.push((base, bytes));
        }

        fn begin(&mut self, name: &str) {
            push_u32(&mut self.structure, FDT_BEGIN_NODE);
            self.structure.extend_from_slice(name.as_bytes());
            self.structure.push(0);
            pad4(&mut self.structure);
        }

        fn end(&mut self) {
            push_u32(&mut self.structure, FDT_END_NODE);
        }

        fn prop(&mut self, name: &str, value: &[u8]) {
            let name_offset = self.name_offset(name);
            push_u32(&mut self.structure, FDT_PROP);
            push_u32(&mut self.structure, value.len() as u32);
            push_u32(&mut self.structure, name_offset);
            self.structure.extend_from_slice(value);
            pad4(&mut self.structure);
        }

        fn prop_cells(&mut self, name: &str, cells: &[u32]) {
            let mut bytes = Vec::with_capacity(cells.len() * 4);
            for cell in cells {
                push_u32(&mut bytes, *cell);
            }
            self.prop(name, &bytes);
        }

        fn prop_str(&mut self, name: &str, value: &str) {
            let mut bytes = value.as_bytes().to_vec();
            bytes.push(0);
            self.prop(name, &bytes);
        }

        fn prop_compat(&mut self, values: &[&str]) {
            let mut bytes = Vec::new();
            for value in values {
                bytes.extend_from_slice(value.as_bytes());
                bytes.push(0);
            }
            self.prop("compatible", &bytes);
        }

        fn name_offset(&mut self, name: &str) -> u32 {
            if let Some((_, offset)) = self.names.iter().find(|(known, _)| known == name) {
                return *offset;
            }
            let offset = self.strings.len() as u32;
            self.strings.extend_from_slice(name.as_bytes());
            self.strings.push(0);
            self.names.push((name.to_string(), offset));
            offset
        }

        fn finish(mut self) -> Vec<u8> {
            push_u32(&mut self.structure, FDT_END);
            let reservation_start = FDT_HEADER_BYTES;
            let reservation_bytes = (self.reservations.len() + 1) * 16;
            let structure_start = reservation_start + reservation_bytes;
            let strings_start = structure_start + self.structure.len();
            let total = strings_start + self.strings.len();
            let mut blob = vec![0u8; FDT_HEADER_BYTES];
            set_u32(&mut blob, 0, FDT_MAGIC);
            set_u32(&mut blob, 4, total as u32);
            set_u32(&mut blob, 8, structure_start as u32);
            set_u32(&mut blob, 12, strings_start as u32);
            set_u32(&mut blob, 16, reservation_start as u32);
            set_u32(&mut blob, 20, 17);
            set_u32(&mut blob, 24, 16);
            set_u32(&mut blob, 28, 0);
            set_u32(&mut blob, 32, self.strings.len() as u32);
            set_u32(&mut blob, 36, self.structure.len() as u32);
            for (base, bytes) in self.reservations {
                push_u64(&mut blob, base);
                push_u64(&mut blob, bytes);
            }
            push_u64(&mut blob, 0);
            push_u64(&mut blob, 0);
            blob.extend_from_slice(&self.structure);
            blob.extend_from_slice(&self.strings);
            blob
        }
    }

    fn begin_root(builder: &mut DtbBuilder) {
        builder.begin("");
        builder.prop_cells("#address-cells", &[2]);
        builder.prop_cells("#size-cells", &[2]);
    }

    fn add_memory(builder: &mut DtbBuilder, regs: &[u32]) {
        builder.begin("memory@80000000");
        builder.prop_str("device_type", "memory");
        builder.prop_cells("reg", regs);
        builder.end();
    }

    fn add_cpus(builder: &mut DtbBuilder, harts: &[(u32, Option<&str>, u32)]) {
        builder.begin("cpus");
        builder.prop_cells("timebase-frequency", &[1_000_003]);
        builder.prop_cells("#address-cells", &[1]);
        builder.prop_cells("#size-cells", &[0]);
        for (hart, status, phandle) in harts {
            builder.begin(&std::format!("cpu@{hart}"));
            builder.prop_str("device_type", "cpu");
            builder.prop_cells("reg", &[*hart]);
            if let Some(status) = status {
                builder.prop_str("status", status);
            }
            builder.begin("interrupt-controller");
            builder.prop("interrupt-controller", &[]);
            builder.prop_cells("#interrupt-cells", &[1]);
            builder.prop_cells("phandle", &[*phandle]);
            builder.prop_compat(&["riscv,cpu-intc"]);
            builder.end();
            builder.end();
        }
        builder.end();
    }

    fn qemu_like_fixture() -> Vec<u8> {
        let mut builder = DtbBuilder::new();
        builder.reserve(0x8000_1000, 0x1000);
        begin_root(&mut builder);
        add_memory(
            &mut builder,
            &[
                0,
                0x8000_0000,
                0,
                0x1000_0000,
                0,
                0xa000_0000,
                0,
                0x0800_0000,
            ],
        );

        builder.begin("reserved-memory");
        builder.prop_cells("#address-cells", &[2]);
        builder.prop_cells("#size-cells", &[2]);
        builder.prop("ranges", &[]);
        builder.begin("firmware@80002000");
        builder.prop_cells("reg", &[0, 0x8000_2000, 0, 0x2000]);
        builder.end();
        builder.end();

        add_cpus(
            &mut builder,
            &[
                (0, Some("okay"), 10),
                (1, Some("disabled"), 11),
                (2, None, 12),
            ],
        );

        builder.begin("soc");
        builder.prop_cells("#address-cells", &[2]);
        builder.prop_cells("#size-cells", &[2]);
        builder.prop("ranges", &[]);

        builder.begin("plic@c000000");
        builder.prop_compat(&["sifive,plic-1.0.0", "riscv,plic0"]);
        builder.prop("interrupt-controller", &[]);
        builder.prop_cells("#interrupt-cells", &[1]);
        builder.prop_cells("phandle", &[9]);
        builder.prop_cells("reg", &[0, 0x0c00_0000, 0, 0x0060_0000]);
        builder.end();

        builder.begin("clint@2000000");
        builder.prop_compat(&["riscv,clint0"]);
        builder.prop_cells("reg", &[0, 0x0200_0000, 0, 0x0001_0000]);
        builder.prop_cells(
            "interrupts-extended",
            &[10, 3, 10, 7, 11, 3, 11, 7, 12, 3, 12, 7],
        );
        builder.end();

        builder.begin("serial@10000000");
        builder.prop_compat(&["ns16550a"]);
        builder.prop_cells("interrupt-parent", &[9]);
        builder.prop_cells("interrupts", &[10]);
        builder.prop_cells("reg", &[0, 0x1000_0000, 0, 0x100]);
        builder.end();

        builder.begin("virtio_mmio@10001000");
        builder.prop_compat(&["virtio,mmio"]);
        builder.prop_cells("interrupt-parent", &[9]);
        builder.prop_cells("interrupts", &[1]);
        builder.prop_cells("reg", &[0, 0x1000_1000, 0, 0x1000]);
        builder.end();

        builder.begin("future@10100000");
        builder.prop_compat(&["vendor,future-device"]);
        builder.prop_str("status", "disabled");
        builder.prop_cells("reg", &[0, 0x1010_0000, 0, 0x1000]);
        builder.end();
        builder.end();
        builder.end();
        builder.finish()
    }

    fn minimal_fixture() -> Vec<u8> {
        let mut builder = DtbBuilder::new();
        begin_root(&mut builder);
        add_memory(&mut builder, &[0, 0x8000_0000, 0, 0x1000_0000]);
        add_cpus(&mut builder, &[(0, None, 1)]);
        builder.end();
        builder.finish()
    }

    fn irq_only_fixture(parent: u32, with_reg: bool) -> Vec<u8> {
        let mut builder = DtbBuilder::new();
        begin_root(&mut builder);
        add_memory(&mut builder, &[0, 0x8000_0000, 0, 0x1000_0000]);
        add_cpus(&mut builder, &[(0, None, 1)]);
        builder.begin("soc");
        builder.prop_cells("#address-cells", &[2]);
        builder.prop_cells("#size-cells", &[2]);
        builder.prop("ranges", &[]);
        builder.prop_cells("interrupt-parent", &[parent]);
        builder.begin("plic@c000000");
        builder.prop_compat(&["riscv,plic0"]);
        builder.prop("interrupt-controller", &[]);
        builder.prop_cells("#interrupt-cells", &[1]);
        builder.prop_cells("phandle", &[9]);
        builder.prop_cells("reg", &[0, 0x0c00_0000, 0, 0x0060_0000]);
        builder.end();
        builder.begin("future");
        builder.prop_compat(&["vendor,future-device"]);
        builder.prop_cells("interrupts", &[4]);
        if with_reg {
            builder.prop_cells("reg", &[0, 0x1010_0000, 0, 0x1000]);
        }
        builder.end();
        builder.end();
        builder.end();
        builder.finish()
    }

    fn mmio_owner_fixture(
        compatible: &str,
        base: u64,
        bytes: u64,
        ram_ranges: &[(u64, u64)],
        memreserve: Option<(u64, u64)>,
        reserved_node: Option<(u64, u64)>,
    ) -> Vec<u8> {
        let mut builder = DtbBuilder::new();
        if let Some((base, bytes)) = memreserve {
            builder.reserve(base, bytes);
        }
        begin_root(&mut builder);
        let mut ram_cells = Vec::with_capacity(ram_ranges.len() * 4);
        for (ram_base, ram_bytes) in ram_ranges {
            ram_cells.extend_from_slice(&[
                (ram_base >> 32) as u32,
                *ram_base as u32,
                (ram_bytes >> 32) as u32,
                *ram_bytes as u32,
            ]);
        }
        add_memory(&mut builder, &ram_cells);
        add_cpus(&mut builder, &[(0, None, 1)]);
        if let Some((reserved_base, reserved_bytes)) = reserved_node {
            builder.begin("reserved-memory");
            builder.prop_cells("#address-cells", &[2]);
            builder.prop_cells("#size-cells", &[2]);
            builder.prop("ranges", &[]);
            builder.begin(&std::format!("firmware@{reserved_base:x}"));
            builder.prop_cells(
                "reg",
                &[
                    (reserved_base >> 32) as u32,
                    reserved_base as u32,
                    (reserved_bytes >> 32) as u32,
                    reserved_bytes as u32,
                ],
            );
            builder.end();
            builder.end();
        }
        builder.begin("soc");
        builder.prop_cells("#address-cells", &[2]);
        builder.prop_cells("#size-cells", &[2]);
        builder.prop("ranges", &[]);
        builder.begin(&std::format!("device@{base:x}"));
        builder.prop_compat(&[compatible]);
        builder.prop_cells(
            "reg",
            &[
                (base >> 32) as u32,
                base as u32,
                (bytes >> 32) as u32,
                bytes as u32,
            ],
        );
        builder.end();
        builder.end();
        builder.end();
        builder.finish()
    }

    fn append_structure_bytes(blob: &mut Vec<u8>, bytes: &[u8]) {
        let structure_start = read_be32(blob, 8).unwrap() as usize;
        let structure_bytes = read_be32(blob, 36).unwrap() as usize;
        let strings_start = read_be32(blob, 12).unwrap() as usize;
        let insert_at = structure_start + structure_bytes;
        blob.splice(insert_at..insert_at, bytes.iter().copied());
        let total = blob.len() as u32;
        set_u32(blob, 4, total);
        set_u32(blob, 12, (strings_start + bytes.len()) as u32);
        set_u32(blob, 36, (structure_bytes + bytes.len()) as u32);
    }

    fn reservation_coverage_fixture(
        ram: &[(u64, u64)],
        reservation: (u64, u64),
        in_reserved_memory: bool,
    ) -> Vec<u8> {
        let mut builder = DtbBuilder::new();
        if !in_reserved_memory {
            builder.reserve(reservation.0, reservation.1);
        }
        begin_root(&mut builder);
        let regs: Vec<u32> = ram
            .iter()
            .flat_map(|(base, bytes)| {
                [
                    (base >> 32) as u32,
                    *base as u32,
                    (bytes >> 32) as u32,
                    *bytes as u32,
                ]
            })
            .collect();
        add_memory(&mut builder, &regs);
        if in_reserved_memory {
            builder.begin("reserved-memory");
            builder.prop_cells("#address-cells", &[2]);
            builder.prop_cells("#size-cells", &[2]);
            builder.prop("ranges", &[]);
            builder.begin(&std::format!("firmware@{:x}", reservation.0));
            builder.prop_cells(
                "reg",
                &[
                    (reservation.0 >> 32) as u32,
                    reservation.0 as u32,
                    (reservation.1 >> 32) as u32,
                    reservation.1 as u32,
                ],
            );
            builder.end();
            builder.end();
        }
        add_cpus(&mut builder, &[(0, None, 1)]);
        builder.end();
        builder.finish()
    }

    #[test]
    fn rejects_noncanonical_roots_ends_node_padding_and_overlapping_reservations() {
        let mut two_roots = DtbBuilder::new();
        begin_root(&mut two_roots);
        add_memory(&mut two_roots, &[0, 0x8000_0000, 0, 0x1000]);
        two_roots.end();
        begin_root(&mut two_roots);
        add_cpus(&mut two_roots, &[(0, None, 1)]);
        two_roots.end();
        assert_eq!(
            parse_dtb(&two_roots.finish()),
            Err(InventoryError::InvalidStructure)
        );

        let mut named_root = minimal_fixture();
        let structure_start = read_be32(&named_root, 8).unwrap() as usize;
        named_root[structure_start + 4] = b'x';
        assert_eq!(
            parse_dtb(&named_root),
            Err(InventoryError::InvalidStructure)
        );

        let mut hidden_tail = minimal_fixture();
        append_structure_bytes(&mut hidden_tail, &FDT_NOP.to_be_bytes());
        assert_eq!(
            parse_dtb(&hidden_tail),
            Err(InventoryError::InvalidStructure)
        );

        let mut duplicate_end = minimal_fixture();
        append_structure_bytes(&mut duplicate_end, &FDT_END.to_be_bytes());
        assert_eq!(
            parse_dtb(&duplicate_end),
            Err(InventoryError::InvalidStructure)
        );

        let mut nop_after_root = minimal_fixture();
        let structure_start = read_be32(&nop_after_root, 8).unwrap() as usize;
        let structure_bytes = read_be32(&nop_after_root, 36).unwrap() as usize;
        let strings_start = read_be32(&nop_after_root, 12).unwrap() as usize;
        nop_after_root.splice(
            structure_start + structure_bytes - 4..structure_start + structure_bytes - 4,
            FDT_NOP.to_be_bytes(),
        );
        let total = nop_after_root.len() as u32;
        set_u32(&mut nop_after_root, 4, total);
        set_u32(&mut nop_after_root, 12, (strings_start + 4) as u32);
        set_u32(&mut nop_after_root, 36, (structure_bytes + 4) as u32);
        assert_eq!(
            parse_dtb(&nop_after_root),
            Err(InventoryError::InvalidStructure)
        );

        let mut node_padding = minimal_fixture();
        let structure_start = read_be32(&node_padding, 8).unwrap() as usize;
        node_padding[structure_start + 5] = 1;
        assert_eq!(
            parse_dtb(&node_padding),
            Err(InventoryError::InvalidStructure)
        );

        let mut overlapping_reservations = DtbBuilder::new();
        overlapping_reservations.reserve(0x8000_1000, 0x2000);
        overlapping_reservations.reserve(0x8000_2000, 0x1000);
        begin_root(&mut overlapping_reservations);
        add_memory(&mut overlapping_reservations, &[0, 0x8000_0000, 0, 0x1000]);
        add_cpus(&mut overlapping_reservations, &[(0, None, 1)]);
        overlapping_reservations.end();
        assert_eq!(
            parse_dtb(&overlapping_reservations.finish()),
            Err(InventoryError::InvalidRange)
        );
    }

    #[test]
    fn reservations_are_covered_by_the_enabled_ram_union() {
        const START: u64 = 0x8000_0000;
        const HALF: u64 = 0x20_0000;
        const CROSSING: (u64, u64) = (START + HALF - 0x1000, 0x2000);
        let adjacent_reversed = [(START + HALF, HALF), (START, HALF)];

        for in_reserved_memory in [false, true] {
            let bytes =
                reservation_coverage_fixture(&adjacent_reversed, CROSSING, in_reserved_memory);
            let inventory = parse_dtb(&bytes).expect("adjacent RAM union covers reservation");
            let kind = if in_reserved_memory {
                RangeKind::ReservedRam
            } else {
                RangeKind::FirmwareReservation
            };
            assert!(inventory
                .ranges()
                .iter()
                .any(|range| range.kind == kind && range.base == CROSSING.0));

            let boundary = reservation_coverage_fixture(
                &adjacent_reversed,
                (START, HALF * 2),
                in_reserved_memory,
            );
            assert!(
                parse_dtb(&boundary).is_ok(),
                "exact union boundaries are covered"
            );

            let hole = reservation_coverage_fixture(
                &[(START, HALF), (START + HALF + 0x1000, HALF)],
                CROSSING,
                in_reserved_memory,
            );
            assert_eq!(parse_dtb(&hole), Err(InventoryError::ReservationOutsideRam));
        }

        let single_range = reservation_coverage_fixture(&[(START, HALF * 2)], CROSSING, false);
        assert!(parse_dtb(&single_range).is_ok());

        let mut disabled_ram = DtbBuilder::new();
        disabled_ram.reserve(CROSSING.0, CROSSING.1);
        begin_root(&mut disabled_ram);
        disabled_ram.begin("memory@80000000");
        disabled_ram.prop_str("device_type", "memory");
        disabled_ram.prop_str("status", "disabled");
        disabled_ram.prop_cells("reg", &[0, START as u32, 0, (HALF * 2) as u32]);
        disabled_ram.end();
        add_cpus(&mut disabled_ram, &[(0, None, 1)]);
        disabled_ram.end();
        assert_eq!(
            parse_dtb(&disabled_ram.finish()),
            Err(InventoryError::MissingEnabledRam)
        );

        let two_ranges = reservation_coverage_fixture(&adjacent_reversed, CROSSING, false);
        assert_eq!(
            parse_dtb_with_limits(
                &two_ranges,
                InventoryLimits {
                    ranges: 1,
                    ..InventoryLimits::M1
                }
            ),
            Err(InventoryError::ResourceBudgetExceeded {
                class: CapacityClass::Range,
                required: 2,
                ceiling: 1,
            })
        );

        let overflow =
            reservation_coverage_fixture(&[(START, HALF * 2)], (u64::MAX - 0xfff, 0x2000), false);
        assert_eq!(parse_dtb(&overflow), Err(InventoryError::InvalidRange));
    }

    #[test]
    fn qemu_like_tree_preserves_all_ranges_harts_devices_and_interrupts() {
        let inventory = parse_dtb(&qemu_like_fixture()).unwrap();
        assert_eq!(inventory.nodes().len(), 17);
        assert!(inventory
            .nodes()
            .iter()
            .any(|node| { node.parent == NodeId::NONE && node.kind == ResourceKind::Empty }));
        assert!(inventory.nodes().iter().all(|node| {
            node.parent == NodeId::NONE
                || inventory
                    .nodes()
                    .iter()
                    .any(|parent| parent.id == node.parent)
        }));
        let ram: Vec<_> = inventory
            .ranges()
            .iter()
            .filter(|range| range.kind == RangeKind::Ram)
            .collect();
        assert_eq!(ram.len(), 2);
        assert_eq!((ram[0].base, ram[0].bytes), (0x8000_0000, 0x1000_0000));
        assert_eq!((ram[1].base, ram[1].bytes), (0xa000_0000, 0x0800_0000));
        assert!(inventory
            .ranges()
            .iter()
            .any(|range| range.kind == RangeKind::FirmwareReservation));
        assert!(inventory
            .ranges()
            .iter()
            .any(|range| range.kind == RangeKind::ReservedRam));

        assert_eq!(inventory.harts().len(), 3);
        assert_eq!(
            inventory
                .harts()
                .iter()
                .filter(|hart| hart.enabled)
                .map(|hart| hart.hart_id)
                .collect::<Vec<_>>(),
            vec![0, 2]
        );
        for kind in [
            ResourceKind::Uart,
            ResourceKind::VirtioMmioTransport,
            ResourceKind::InterruptController,
            ResourceKind::TimerIpi,
            ResourceKind::MmioOther,
        ] {
            assert!(inventory.nodes().iter().any(|node| node.kind == kind));
        }
        assert_eq!(inventory.interrupts().len(), 3);
    }

    #[test]
    fn topology_nodes_are_bounded_and_bound_into_digest_without_resource_objects() {
        let bytes = minimal_fixture();
        let inventory = parse_dtb(&bytes).unwrap();
        assert_eq!(inventory.nodes().len(), 5);
        assert_eq!(
            inventory
                .nodes()
                .iter()
                .filter(|node| node.kind == ResourceKind::Empty)
                .count(),
            2
        );
        assert_eq!(inventory.ranges().len(), 1);
        assert_eq!(inventory.harts().len(), 1);
        assert_eq!(inventory.interrupts().len(), 0);
        assert!(inventory.nodes().iter().all(|node| {
            node.parent == NodeId::NONE
                || inventory
                    .nodes()
                    .iter()
                    .any(|parent| parent.id == node.parent)
        }));
        assert_eq!(
            parse_dtb_with_limits(
                &bytes,
                InventoryLimits {
                    nodes: 4,
                    ..InventoryLimits::M1
                }
            ),
            Err(InventoryError::ResourceBudgetExceeded {
                class: CapacityClass::Node,
                required: 5,
                ceiling: 4,
            })
        );
        let mut changed = inventory;
        let topology = changed
            .nodes()
            .iter()
            .position(|node| node.kind == ResourceKind::Empty)
            .unwrap();
        changed.nodes[topology].enabled = false;
        assert_ne!(changed.canonical_digest(), inventory.canonical_digest());

        let mut duplicate_topology_phandle = DtbBuilder::new();
        begin_root(&mut duplicate_topology_phandle);
        add_memory(
            &mut duplicate_topology_phandle,
            &[0, 0x8000_0000, 0, 0x1000_0000],
        );
        add_cpus(&mut duplicate_topology_phandle, &[(0, None, 1)]);
        for name in ["aliases", "chosen"] {
            duplicate_topology_phandle.begin(name);
            duplicate_topology_phandle.prop_cells("phandle", &[77]);
            duplicate_topology_phandle.end();
        }
        duplicate_topology_phandle.end();
        assert_eq!(
            parse_dtb(&duplicate_topology_phandle.finish()),
            Err(InventoryError::DuplicatePhandle)
        );
    }

    #[test]
    fn irq_only_unknown_nodes_check_parent_before_unsupported_admission() {
        assert!(matches!(
            parse_dtb(&irq_only_fixture(9, false)),
            Err(InventoryError::UnsupportedResource { node }) if node.is_present()
        ));
        assert_eq!(
            parse_dtb(&irq_only_fixture(99, false)),
            Err(InventoryError::UnknownInterruptParent)
        );

        let with_reg = parse_dtb(&irq_only_fixture(9, true)).unwrap();
        let unknown = with_reg
            .nodes()
            .iter()
            .find(|node| node.kind == ResourceKind::MmioOther)
            .unwrap();
        assert_eq!(
            with_reg
                .interrupts()
                .iter()
                .filter(|irq| irq.node == unknown.id)
                .count(),
            1
        );
        assert!(with_reg
            .ranges()
            .iter()
            .any(|range| { range.node == unknown.id && range.kind == RangeKind::Mmio }));
        assert_eq!(
            parse_dtb(&irq_only_fixture(99, true)),
            Err(InventoryError::UnknownInterruptParent)
        );
        assert_eq!(
            parse_dtb_with_limits(
                &irq_only_fixture(9, false),
                InventoryLimits {
                    interrupts: 0,
                    ..InventoryLimits::M1
                }
            ),
            Err(InventoryError::ResourceBudgetExceeded {
                class: CapacityClass::Interrupt,
                required: 1,
                ceiling: 0,
            })
        );
    }

    #[test]
    fn nested_bus_translation_and_empty_ranges_are_exact() {
        let mut builder = DtbBuilder::new();
        begin_root(&mut builder);
        add_memory(&mut builder, &[0, 0x8000_0000, 0, 0x1000_0000]);
        add_cpus(&mut builder, &[(0, None, 1)]);
        builder.begin("bus@4000000");
        builder.prop_cells("#address-cells", &[1]);
        builder.prop_cells("#size-cells", &[1]);
        builder.prop_cells("ranges", &[0, 0, 0x0400_0000, 0x0001_0000]);
        builder.begin("serial@800");
        builder.prop_compat(&["ns16550a"]);
        builder.prop_cells("reg", &[0x800, 0x100]);
        builder.end();
        builder.end();
        builder.end();
        let inventory = parse_dtb(&builder.finish()).unwrap();
        assert!(inventory.ranges().iter().any(|range| {
            range.kind == RangeKind::Mmio && range.base == 0x0400_0800 && range.bytes == 0x100
        }));
    }

    #[test]
    fn missing_ranges_is_not_identity() {
        let mut builder = DtbBuilder::new();
        begin_root(&mut builder);
        add_memory(&mut builder, &[0, 0x8000_0000, 0, 0x1000_0000]);
        add_cpus(&mut builder, &[(0, None, 1)]);
        builder.begin("bus");
        builder.prop_cells("#address-cells", &[1]);
        builder.prop_cells("#size-cells", &[1]);
        builder.begin("serial@800");
        builder.prop_compat(&["ns16550a"]);
        builder.prop_cells("reg", &[0x800, 0x100]);
        builder.end();
        builder.end();
        builder.end();
        assert_eq!(
            parse_dtb(&builder.finish()),
            Err(InventoryError::MissingBusTranslation)
        );
    }

    #[test]
    fn capacity_exhaustion_is_structured_and_never_truncates() {
        let limits = InventoryLimits {
            nodes: 1,
            ..InventoryLimits::M1
        };
        assert_eq!(
            parse_dtb_with_limits(&minimal_fixture(), limits),
            Err(InventoryError::ResourceBudgetExceeded {
                class: CapacityClass::Node,
                required: 2,
                ceiling: 1,
            })
        );
    }

    #[test]
    fn execution_hart_projection_is_exact_and_bounded() {
        let mut sparse = DtbBuilder::new();
        begin_root(&mut sparse);
        add_memory(&mut sparse, &[0, 0x8000_0000, 0, 0x1000_0000]);
        add_cpus(&mut sparse, &[(0, None, 1), (2, None, 2)]);
        sparse.end();
        let inventory = parse_dtb(&sparse.finish()).unwrap();
        assert_eq!(inventory.enabled_hart_mask(4, 0).unwrap(), 0b0101);
        assert_eq!(
            inventory.enabled_hart_mask(4, 1),
            Err(InventoryError::InitHartNotEnabled)
        );

        let mut outside_profile = DtbBuilder::new();
        begin_root(&mut outside_profile);
        add_memory(&mut outside_profile, &[0, 0x8000_0000, 0, 0x1000_0000]);
        add_cpus(&mut outside_profile, &[(0, None, 1), (4, None, 2)]);
        outside_profile.end();
        let inventory = parse_dtb(&outside_profile.finish()).unwrap();
        assert_eq!(
            inventory.enabled_hart_mask(4, 0),
            Err(InventoryError::ResourceBudgetExceeded {
                class: CapacityClass::HartExecutionSlot,
                required: 5,
                ceiling: 4,
            })
        );
    }

    #[test]
    fn duplicate_hart_and_overlapping_ram_fail_closed() {
        let mut duplicate_hart = DtbBuilder::new();
        begin_root(&mut duplicate_hart);
        add_memory(&mut duplicate_hart, &[0, 0x8000_0000, 0, 0x1000_0000]);
        add_cpus(&mut duplicate_hart, &[(0, None, 1), (0, None, 2)]);
        duplicate_hart.end();
        assert_eq!(
            parse_dtb(&duplicate_hart.finish()),
            Err(InventoryError::DuplicateHart)
        );

        let mut overlap = DtbBuilder::new();
        begin_root(&mut overlap);
        add_memory(
            &mut overlap,
            &[
                0,
                0x8000_0000,
                0,
                0x1000_0000,
                0,
                0x8800_0000,
                0,
                0x1000_0000,
            ],
        );
        add_cpus(&mut overlap, &[(0, None, 1)]);
        overlap.end();
        assert_eq!(
            parse_dtb(&overlap.finish()),
            Err(InventoryError::OverlappingRam)
        );
    }

    #[test]
    fn malformed_header_interrupt_parent_and_property_after_child_are_rejected() {
        let mut bad_header = minimal_fixture();
        bad_header[0] = 0;
        assert_eq!(parse_dtb(&bad_header), Err(InventoryError::InvalidHeader));

        let mut missing_parent = DtbBuilder::new();
        begin_root(&mut missing_parent);
        add_memory(&mut missing_parent, &[0, 0x8000_0000, 0, 0x1000_0000]);
        add_cpus(&mut missing_parent, &[(0, None, 1)]);
        missing_parent.begin("serial@10000000");
        missing_parent.prop_compat(&["ns16550a"]);
        missing_parent.prop_cells("reg", &[0, 0x1000_0000, 0, 0x100]);
        missing_parent.prop_cells("interrupt-parent", &[99]);
        missing_parent.prop_cells("interrupts", &[1]);
        missing_parent.end();
        missing_parent.end();
        assert_eq!(
            parse_dtb(&missing_parent.finish()),
            Err(InventoryError::UnknownInterruptParent)
        );

        let mut late_property = DtbBuilder::new();
        begin_root(&mut late_property);
        add_memory(&mut late_property, &[0, 0x8000_0000, 0, 0x1000_0000]);
        late_property.prop_cells("#address-cells", &[2]);
        late_property.end();
        assert_eq!(
            parse_dtb(&late_property.finish()),
            Err(InventoryError::InvalidStructure)
        );
    }

    #[test]
    fn duplicate_known_property_and_shared_mmio_page_fail_closed() {
        let mut duplicate_cells = DtbBuilder::new();
        begin_root(&mut duplicate_cells);
        duplicate_cells.prop_cells("#address-cells", &[2]);
        duplicate_cells.end();
        assert_eq!(
            parse_dtb(&duplicate_cells.finish()),
            Err(InventoryError::InvalidCells)
        );

        let mut shared_page = DtbBuilder::new();
        begin_root(&mut shared_page);
        add_memory(&mut shared_page, &[0, 0x8000_0000, 0, 0x1000_0000]);
        add_cpus(&mut shared_page, &[(0, None, 1)]);
        shared_page.begin("soc");
        shared_page.prop_cells("#address-cells", &[2]);
        shared_page.prop_cells("#size-cells", &[2]);
        shared_page.prop("ranges", &[]);
        shared_page.begin("serial@10000000");
        shared_page.prop_compat(&["ns16550a"]);
        shared_page.prop_cells("reg", &[0, 0x1000_0000, 0, 0x100]);
        shared_page.end();
        shared_page.begin("other@10000200");
        shared_page.prop_compat(&["vendor,other"]);
        shared_page.prop_cells("reg", &[0, 0x1000_0200, 0, 0x100]);
        shared_page.end();
        shared_page.end();
        shared_page.end();
        assert_eq!(
            parse_dtb(&shared_page.finish()),
            Err(InventoryError::MmioIsolationConflict)
        );
    }

    #[test]
    fn rounded_device_pages_are_exclusive_of_ram_and_reserved_owners() {
        for compatible in ["ns16550a", "virtio,mmio"] {
            for (base, bytes) in [(0x8100_1000, 0x100), (0x8100_0f80, 0x100)] {
                assert_eq!(
                    parse_dtb(&mmio_owner_fixture(
                        compatible,
                        base,
                        bytes,
                        &[(0x8000_0000, 0x1000_0000)],
                        None,
                        None,
                    )),
                    Err(InventoryError::MmioIsolationConflict),
                    "{compatible} {base:#x}+{bytes:#x} overlaps enabled RAM"
                );
            }
            assert_eq!(
                parse_dtb(&mmio_owner_fixture(
                    compatible,
                    0x8100_2000,
                    0x80,
                    &[(0x8000_0000, 0x1000_0000)],
                    Some((0x8100_2080, 0x80)),
                    None,
                )),
                Err(InventoryError::MmioIsolationConflict),
                "{compatible} rounded page overlaps a firmware reservation"
            );
            assert_eq!(
                parse_dtb(&mmio_owner_fixture(
                    compatible,
                    0x8100_2000,
                    0x80,
                    &[(0x8000_0000, 0x1000_0000)],
                    None,
                    Some((0x8100_2080, 0x80)),
                )),
                Err(InventoryError::MmioIsolationConflict),
                "{compatible} rounded page overlaps reserved-memory"
            );
            assert!(parse_dtb(&mmio_owner_fixture(
                compatible,
                0x1000_0000,
                0x100,
                &[(0x8000_0000, 0x1000_0000)],
                None,
                None,
            ))
            .is_ok());
        }

        for compatible in ["ns16550a", "virtio,mmio"] {
            assert_eq!(
                parse_dtb(&mmio_owner_fixture(
                    compatible,
                    0x8100_0f80,
                    0x80,
                    &[(0x8000_0000, 0x0100_0f00)],
                    None,
                    None,
                )),
                Err(InventoryError::MmioIsolationConflict),
                "{compatible} exact bytes are disjoint but their page overlaps RAM"
            );
        }
        assert_eq!(
            parse_dtb(&mmio_owner_fixture(
                "ns16550a",
                u64::MAX - 0x100,
                1,
                &[(0x8000_0000, 0x1000_0000)],
                None,
                None,
            )),
            Err(InventoryError::AddressOverflow)
        );

        // This uses two RAM ranges plus the five current legacy reservations from frames::init.
        // Without parser admission, the source-owned FrameLedger can allocate the high range,
        // including any device window placed there.
        let mut ledger = crate::frame_ledger::FrameLedger::build(
            &[
                crate::frame_ledger::Interval {
                    start: 0x8000_0000,
                    end: 0x9000_0000,
                },
                crate::frame_ledger::Interval {
                    start: 0xa000_0000,
                    end: 0xa800_0000,
                },
            ],
            &[
                crate::frame_ledger::Reservation {
                    range: crate::frame_ledger::Interval {
                        start: 0x8000_0000,
                        end: 0x8400_0000,
                    },
                    reason: crate::frame_ledger::RES_LEGACY_BOOT_DOMAIN,
                },
                crate::frame_ledger::Reservation {
                    range: crate::frame_ledger::Interval {
                        start: 0x8500_0000,
                        end: 0x8700_0000,
                    },
                    reason: crate::frame_ledger::RES_LEGACY_IMAGE,
                },
                crate::frame_ledger::Reservation {
                    range: crate::frame_ledger::Interval {
                        start: 0x8700_0000,
                        end: 0x8900_0000,
                    },
                    reason: crate::frame_ledger::RES_LEGACY_IMAGE,
                },
                crate::frame_ledger::Reservation {
                    range: crate::frame_ledger::Interval {
                        start: 0x8900_0000,
                        end: 0x8e20_0000,
                    },
                    reason: crate::frame_ledger::RES_LEGACY_IMAGE,
                },
                crate::frame_ledger::Reservation {
                    range: crate::frame_ledger::Interval {
                        start: 0x8fe0_0000,
                        end: 0x9000_0000,
                    },
                    reason: crate::frame_ledger::RES_LEGACY_HIGH_GUARD,
                },
            ],
        )
        .unwrap();
        assert_eq!(ledger.allocate_at_or_above(0xa000_0000), Some(0xa000_0000));
        assert_eq!(
            parse_dtb(&mmio_owner_fixture(
                "ns16550a",
                0xa000_1000,
                0x80,
                &[(0x8000_0000, 0x1000_0000), (0xa000_0000, 0x0800_0000)],
                None,
                None,
            )),
            Err(InventoryError::MmioIsolationConflict)
        );
    }

    #[test]
    fn reservation_block_order_is_not_assumed() {
        let original = minimal_fixture();
        let original_inventory = parse_dtb(&original).unwrap();
        let old_structure_start = read_be32(&original, 8).unwrap() as usize;
        let old_strings_start = read_be32(&original, 12).unwrap() as usize;
        let structure_bytes = read_be32(&original, 36).unwrap() as usize;
        let strings_bytes = read_be32(&original, 32).unwrap() as usize;
        let reservation = &original[FDT_HEADER_BYTES..old_structure_start];
        let structure = &original[old_structure_start..old_structure_start + structure_bytes];
        let strings = &original[old_strings_start..old_strings_start + strings_bytes];

        let structure_start = FDT_HEADER_BYTES;
        let strings_start = structure_start + structure.len();
        let reservation_start = (strings_start + strings.len() + 7) & !7;
        let total = reservation_start + reservation.len();
        let mut reordered = vec![0u8; FDT_HEADER_BYTES];
        reordered.extend_from_slice(structure);
        reordered.extend_from_slice(strings);
        reordered.resize(reservation_start, 0);
        reordered.extend_from_slice(reservation);
        set_u32(&mut reordered, 0, FDT_MAGIC);
        set_u32(&mut reordered, 4, total as u32);
        set_u32(&mut reordered, 8, structure_start as u32);
        set_u32(&mut reordered, 12, strings_start as u32);
        set_u32(&mut reordered, 16, reservation_start as u32);
        set_u32(&mut reordered, 20, 17);
        set_u32(&mut reordered, 24, 16);
        set_u32(&mut reordered, 32, strings.len() as u32);
        set_u32(&mut reordered, 36, structure.len() as u32);

        let reordered_inventory = parse_dtb(&reordered).unwrap();
        assert_eq!(reordered_inventory, original_inventory);
        assert_eq!(
            reordered_inventory.canonical_digest(),
            original_inventory.canonical_digest()
        );
    }

    #[test]
    fn canonical_inventory_digest_is_stable_and_ignores_unused_capacity() {
        let inventory = parse_dtb(&qemu_like_fixture()).unwrap();
        assert_eq!(inventory.canonical_digest(), inventory.canonical_digest());

        let mut padded = inventory;
        padded.nodes[padded.node_count] = ResourceNode {
            id: NodeId(0xdead_beef),
            parent: NodeId(0xcafe_babe),
            kind: ResourceKind::VirtioMmioTransport,
            enabled: true,
            compatible_hash: 0x1122_3344_5566_7788,
            phandle: 0x1234,
            interrupt_cells: 7,
        };
        padded.ranges[padded.range_count] = ResourceRange {
            node: NodeId(0xdead_beef),
            kind: RangeKind::Mmio,
            enabled: true,
            base: 0x1000,
            bytes: 0x2000,
        };
        padded.harts[padded.hart_count] = HartResource {
            node: NodeId(0xdead_beef),
            hart_id: 99,
            enabled: true,
        };
        let mut interrupt_cells = [0; MAX_INTERRUPT_CELLS];
        interrupt_cells[..2].copy_from_slice(&[1, 2]);
        padded.interrupts[padded.interrupt_count] = InterruptProperty {
            node: NodeId(0xdead_beef),
            parent_phandle: 99,
            extended: true,
            cell_count: 2,
            cells: interrupt_cells,
        };
        assert_eq!(padded.canonical_digest(), inventory.canonical_digest());

        let mut unused_interrupt_tail = inventory;
        let interrupt = &mut unused_interrupt_tail.interrupts[0];
        let unused = usize::from(interrupt.cell_count);
        assert!(unused < MAX_INTERRUPT_CELLS);
        interrupt.cells[unused] = 0xfeed_beef;
        assert_eq!(
            unused_interrupt_tail.canonical_digest(),
            inventory.canonical_digest()
        );
    }

    #[test]
    fn canonical_inventory_digest_changes_for_each_populated_fact_class() {
        let inventory = parse_dtb(&qemu_like_fixture()).unwrap();
        let expected = inventory.canonical_digest();

        let mut node_changed = inventory;
        node_changed.nodes[0].compatible_hash ^= 1;
        assert_ne!(node_changed.canonical_digest(), expected);

        let mut range_changed = inventory;
        range_changed.ranges[0].bytes ^= 1;
        assert_ne!(range_changed.canonical_digest(), expected);

        let mut hart_changed = inventory;
        hart_changed.harts[0].hart_id ^= 1;
        assert_ne!(hart_changed.canonical_digest(), expected);

        let mut interrupt_changed = inventory;
        interrupt_changed.interrupts[0].cells[0] ^= 1;
        assert_ne!(interrupt_changed.canonical_digest(), expected);
    }

    // Shared only with the SoS Host gate; the real parser and original HS authority own facts.
    pub(crate) fn clock_rate_bound_facts() -> BootInventoryBindingFacts {
        fn tree(properties: &[&[u8]]) -> Vec<u8> {
            let mut builder = DtbBuilder::new();
            begin_root(&mut builder);
            add_memory(&mut builder, &[0, 0x8000_0000, 0, 0x1000_0000]);
            builder.begin("cpus");
            builder.prop_cells("#address-cells", &[1]);
            builder.prop_cells("#size-cells", &[0]);
            for value in properties {
                builder.prop("timebase-frequency", value);
            }
            builder.begin("cpu@0");
            builder.prop_str("device_type", "cpu");
            builder.prop_cells("reg", &[0]);
            builder.end();
            builder.end();
            builder.end();
            builder.finish()
        }
        let rate = 1_000_003u32.to_be_bytes();
        let inventory = parse_dtb(&tree(&[&rate])).unwrap();
        assert_eq!(inventory.timebase_frequency(), Some(1_000_003));
        assert!(parse_dtb(&tree(&[&[0; 4]])).is_err());
        assert!(parse_dtb(&tree(&[&[1; 8]])).is_err());
        assert!(parse_dtb(&tree(&[&rate, &rate])).is_err());
        let missing = parse_dtb(&tree(&[])).unwrap();
        assert_eq!(missing.timebase_frequency(), None);
        let changed_rate = 1_000_033u32.to_be_bytes();
        let changed = parse_dtb(&tree(&[&changed_rate])).unwrap();
        assert_ne!(inventory.canonical_digest(), changed.canonical_digest());
        let request = binding_request(&inventory);
        let mut authority = InventoryAuthorityState::empty();
        authority.record_discovered(4).unwrap();
        assert_eq!(
            authority.bind_boot_generation(request, inventory.canonical_digest(), None, 4),
            Err(InventoryTransitionError::Conflict)
        );
        assert_eq!(
            authority.bind_boot_generation(
                request,
                inventory.canonical_digest(),
                changed.timebase_frequency(),
                4
            ),
            Err(InventoryTransitionError::Conflict)
        );
        authority
            .bind_boot_generation(
                request,
                inventory.canonical_digest(),
                inventory.timebase_frequency(),
                4,
            )
            .unwrap()
            .facts()
    }

    fn binding_request(inventory: &PlatformInventory) -> BootGenerationBindingRequest {
        BootGenerationBindingRequest::new(
            7,
            11,
            13,
            17,
            [1; 32],
            [2; 32],
            [3; 32],
            inventory.canonical_digest(),
            19,
            1_000_003,
        )
        .unwrap()
    }

    fn terminal_response(
        bound: InventoryBoundReceipt,
        operation: HandoffOperation,
        root_set_digest: [u8; 32],
        operation_digest: [u8; 32],
        terminal_sequence: u64,
    ) -> BootPrivateHandoffParts {
        let mut response = BootPrivateHandoffParts {
            owner: HandoffOwner::HiveBase,
            operation,
            status: HandoffStatus::Success,
            sequence: 23,
            correlation_digest: [24; 32],
            boot_attempt: bound.boot_attempt(),
            physical_slot_generation: bound.physical_slot_generation(),
            source_lease_epoch: bound.source_lease_epoch(),
            bundle_bytes: 4096,
            generation_sequence: 25,
            trust_policy_epoch: 26,
            source_window_id: 27,
            source_window_bytes: 2 * 1024 * 1024,
            boot_generation: bound.boot_generation(),
            resource_operation_floor: bound.resource_operation_floor(),
            inventory_transition_sequence: terminal_sequence,
            timebase_frequency: 1_000_003,
            bundle_digest: bound.bundle_digest(),
            machine_policy_digest: bound.machine_policy_digest(),
            block_resource_digest: bound.block_resource_digest(),
            inventory_digest: bound.discovered_inventory_digest(),
            binding_digest: bound.binding_digest(),
            operation_digest,
            receipt_digest: [0; 32],
            failure_reason: 0,
            root_set_digest,
            m1_local_source: bound.m1_local_source(),
        };
        response.receipt_digest = boot_private_handoff_success_receipt_digest(response)
            .unwrap()
            .bytes();
        response
    }

    fn source_release(
        bound: InventoryBoundReceipt,
        operation_digest: [u8; 32],
    ) -> BootBundleSourceReleaseReceipt {
        BootBundleSourceReleaseReceipt::new(
            bound.boot_attempt(),
            bound.physical_slot_generation(),
            bound.source_lease_epoch(),
            bound.boot_generation(),
            bound.bundle_digest(),
            operation_digest,
        )
        .unwrap()
    }

    fn source_rollback(
        bound: InventoryBoundReceipt,
        rollback_digest: [u8; 32],
    ) -> BootBundleSourceRollbackReceipt {
        BootBundleSourceRollbackReceipt::new(
            bound.boot_attempt(),
            bound.physical_slot_generation(),
            bound.source_lease_epoch(),
            bound.boot_generation(),
            bound.bundle_digest(),
            rollback_digest,
        )
        .unwrap()
    }

    #[test]
    fn inventory_binding_transition_is_single_authority_and_exactly_idempotent() {
        let inventory = parse_dtb(&qemu_like_fixture()).unwrap();
        let request = binding_request(&inventory);
        let inventory_digest = inventory.canonical_digest();
        let mut authority = InventoryAuthorityState::empty();
        assert_eq!(
            authority.bind_boot_generation(request, inventory_digest, Some(1_000_003), 4),
            Err(InventoryTransitionError::WrongState)
        );
        authority.record_discovered(4).unwrap();

        let receipt = authority
            .bind_boot_generation(request, inventory_digest, Some(1_000_003), 4)
            .unwrap();
        assert_eq!(receipt.transition_sequence(), 2);
        assert_eq!(
            authority.bind_boot_generation(request, inventory_digest, Some(1_000_003), 4),
            Ok(receipt)
        );
        assert_eq!(
            authority.bind_boot_generation(request, inventory_digest, Some(1_000_003), 5),
            Err(InventoryTransitionError::WrongHart)
        );

        let mut different_generation = request;
        different_generation.boot_generation += 1;
        assert_eq!(
            authority.bind_boot_generation(
                different_generation,
                inventory_digest,
                Some(1_000_003),
                4
            ),
            Err(InventoryTransitionError::Conflict)
        );
        let mut different_source = request;
        different_source.source_lease_epoch += 1;
        assert_eq!(
            authority.bind_boot_generation(different_source, inventory_digest, Some(1_000_003), 4),
            Err(InventoryTransitionError::Conflict)
        );
        let mut different_policy = request;
        different_policy.machine_policy_digest[0] ^= 1;
        assert_eq!(
            authority.bind_boot_generation(different_policy, inventory_digest, Some(1_000_003), 4),
            Err(InventoryTransitionError::Conflict)
        );
        let mut different_inventory = request;
        different_inventory.discovered_inventory_digest[0] ^= 1;
        assert_eq!(
            authority.bind_boot_generation(
                different_inventory,
                inventory_digest,
                Some(1_000_003),
                4
            ),
            Err(InventoryTransitionError::Conflict)
        );
        assert_eq!(
            authority.bind_boot_generation(
                different_inventory,
                inventory_digest,
                Some(1_000_003),
                5
            ),
            Err(InventoryTransitionError::WrongHart)
        );
        assert_eq!(
            authority.bind_boot_generation(request, inventory_digest, Some(1_000_003), 4),
            Ok(receipt)
        );
    }

    #[test]
    fn binding_request_rejects_zero_authority_facts() {
        let digest = [1; 32];
        assert!(BootGenerationBindingRequest::new(
            0, 1, 1, 1, digest, digest, digest, digest, 1, 1_000_003
        )
        .is_none());
        assert!(BootGenerationBindingRequest::new(
            1, 0, 1, 1, digest, digest, digest, digest, 1, 1_000_003
        )
        .is_none());
        assert!(BootGenerationBindingRequest::new(
            1, 1, 1, 1, [0; 32], digest, digest, digest, 1, 1_000_003
        )
        .is_none());
        assert!(BootGenerationBindingRequest::new(
            1, 1, 1, 1, digest, digest, digest, digest, 0, 1_000_003
        )
        .is_none());
    }

    #[test]
    fn inventory_binding_rejects_wrong_phases_and_sequence_exhaustion() {
        let inventory = parse_dtb(&qemu_like_fixture()).unwrap();
        let request = binding_request(&inventory);
        let inventory_digest = inventory.canonical_digest();

        let mut frozen = InventoryAuthorityState::empty();
        frozen.record_discovered(4).unwrap();
        let bound = frozen
            .bind_boot_generation(request, inventory_digest, Some(1_000_003), 4)
            .unwrap();
        let operation_digest = [31; 32];
        let root_set_digest = [30; 32];
        let prepared = frozen
            .preflight_frozen(
                bound,
                source_release(bound, operation_digest),
                terminal_response(
                    bound,
                    HandoffOperation::CommitMaterialized,
                    root_set_digest,
                    operation_digest,
                    3,
                ),
                4,
            )
            .unwrap();
        frozen.commit_frozen(prepared);
        assert_eq!(
            frozen.bind_boot_generation(request, inventory_digest, Some(1_000_003), 4),
            Err(InventoryTransitionError::WrongState)
        );

        let mut failed = InventoryAuthorityState::empty();
        failed.state = SlotState::DiscoveryFailed(InventoryError::InvalidStructure);
        assert_eq!(
            failed.bind_boot_generation(request, inventory_digest, Some(1_000_003), 4),
            Err(InventoryTransitionError::WrongState)
        );

        let mut exhausted = InventoryAuthorityState::empty();
        exhausted.record_discovered(4).unwrap();
        exhausted.transition_sequence = u64::MAX;
        assert_eq!(
            exhausted.bind_boot_generation(request, inventory_digest, Some(1_000_003), 4),
            Err(InventoryTransitionError::SequenceExhausted)
        );
    }

    #[test]
    fn inventory_terminal_receipts_are_typed_exact_and_mutually_exclusive() {
        let inventory = parse_dtb(&qemu_like_fixture()).unwrap();
        let request = binding_request(&inventory);
        let inventory_digest = inventory.canonical_digest();
        let mut frozen = InventoryAuthorityState::empty();
        frozen.record_discovered(4).unwrap();
        let bound = frozen
            .bind_boot_generation(request, inventory_digest, Some(1_000_003), 4)
            .unwrap();
        let operation_digest = [32; 32];
        let root_set_digest = [31; 32];
        let response = terminal_response(
            bound,
            HandoffOperation::CommitMaterialized,
            root_set_digest,
            operation_digest,
            3,
        );
        let prepared = frozen
            .preflight_frozen(bound, source_release(bound, operation_digest), response, 4)
            .unwrap();
        let receipt = frozen.commit_frozen(prepared);
        assert_eq!(frozen.frozen_receipt(), Some(receipt));
        assert_eq!(receipt.transition_sequence(), 3);
        assert_eq!(receipt.source_window_id(), 27);
        assert_ne!(receipt.response_receipt_digest(), [0; 32]);
        assert_eq!(
            receipt.source_release().operation_digest(),
            operation_digest
        );

        let mut failed = InventoryAuthorityState::empty();
        failed.record_discovered(4).unwrap();
        let bound = failed
            .bind_boot_generation(request, inventory_digest, Some(1_000_003), 4)
            .unwrap();
        let rollback_digest = [33; 32];
        let response = terminal_response(
            bound,
            HandoffOperation::CommitRolledBack,
            [0; 32],
            rollback_digest,
            3,
        );
        let prepared = failed
            .preflight_failed(bound, source_rollback(bound, rollback_digest), response, 4)
            .unwrap();
        let receipt = failed.commit_failed(prepared);
        assert_eq!(receipt.transition_sequence(), 3);
        assert_eq!(receipt.source_rollback().rollback_digest(), rollback_digest);
        assert_eq!(failed.frozen_receipt(), None);
        assert!(matches!(failed.state, SlotState::GenerationFailed(_)));
    }

    #[test]
    fn terminal_preflight_rejects_wrong_hart_stale_sequence_and_response_substitution() {
        let inventory = parse_dtb(&qemu_like_fixture()).unwrap();
        let request = binding_request(&inventory);
        let inventory_digest = inventory.canonical_digest();
        let mut authority = InventoryAuthorityState::empty();
        authority.record_discovered(4).unwrap();
        let bound = authority
            .bind_boot_generation(request, inventory_digest, Some(1_000_003), 4)
            .unwrap();
        let operation_digest = [34; 32];
        let root_set_digest = [35; 32];
        let release = source_release(bound, operation_digest);
        let response = terminal_response(
            bound,
            HandoffOperation::CommitMaterialized,
            root_set_digest,
            operation_digest,
            3,
        );
        assert!(matches!(
            authority.preflight_frozen(bound, release, response, 5),
            Err(InventoryTransitionError::WrongHart)
        ));

        let stale = terminal_response(
            bound,
            HandoffOperation::CommitMaterialized,
            root_set_digest,
            operation_digest,
            2,
        );
        assert!(matches!(
            authority.preflight_frozen(bound, release, stale, 4),
            Err(InventoryTransitionError::Conflict)
        ));

        let mut substituted = response;
        substituted.binding_digest[0] ^= 1;
        substituted.receipt_digest = boot_private_handoff_success_receipt_digest(substituted)
            .unwrap()
            .bytes();
        assert!(matches!(
            authority.preflight_frozen(bound, release, substituted, 4),
            Err(InventoryTransitionError::Conflict)
        ));
        assert!(matches!(authority.state, SlotState::Bound(_)));
    }

    #[test]
    fn inventory_binding_digest_binds_every_request_field_and_sequence() {
        let inventory = parse_dtb(&qemu_like_fixture()).unwrap();
        let request = binding_request(&inventory);
        let baseline = InventoryBoundReceipt::from_request(request, 2)
            .unwrap()
            .binding_digest();
        assert_ne!(baseline, [0; 32]);

        let mut variants = [request; 9];
        variants[0].boot_generation ^= 1;
        variants[1].boot_attempt ^= 1;
        variants[2].physical_slot_generation ^= 1;
        variants[3].source_lease_epoch ^= 1;
        variants[4].bundle_digest[0] ^= 1;
        variants[5].machine_policy_digest[0] ^= 1;
        variants[6].block_resource_digest[0] ^= 1;
        variants[7].discovered_inventory_digest[0] ^= 1;
        variants[8].resource_operation_floor ^= 1;
        for variant in variants {
            assert_ne!(
                InventoryBoundReceipt::from_request(variant, 2)
                    .unwrap()
                    .binding_digest(),
                baseline
            );
        }
        assert_ne!(
            InventoryBoundReceipt::from_request(request, 3)
                .unwrap()
                .binding_digest(),
            baseline
        );
    }

    #[test]
    fn externally_exported_dtb_uses_the_same_parser_when_requested() {
        let Ok(path) = std::env::var("SCRIPTOS_QEMU_DTB") else {
            return;
        };
        let blob = std::fs::read(path).unwrap();
        let inventory = parse_dtb(&blob).unwrap();
        assert!(inventory.first_enabled_ram().is_some());
        assert!(inventory.harts().iter().any(|hart| hart.enabled));
        assert!(inventory.nodes().iter().all(|node| {
            node.parent == NodeId::NONE
                || inventory
                    .nodes()
                    .iter()
                    .any(|parent| parent.id == node.parent)
        }));
    }

    fn push_u32(bytes: &mut Vec<u8>, value: u32) {
        bytes.extend_from_slice(&value.to_be_bytes());
    }

    fn push_u64(bytes: &mut Vec<u8>, value: u64) {
        bytes.extend_from_slice(&value.to_be_bytes());
    }

    fn set_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
    }

    fn pad4(bytes: &mut Vec<u8>) {
        while bytes.len() % 4 != 0 {
            bytes.push(0);
        }
    }
}
