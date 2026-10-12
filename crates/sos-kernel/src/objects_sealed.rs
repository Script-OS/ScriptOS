//! Sealed cache custody in the original non-IPC object authority. Public references consume
//! this exact slot generation; physical closure remains here until the original HS terminal.

use core::mem::MaybeUninit;
use security::RevocationStamp;

use shared::{
    kernel_abi::{HandleType, KernelStatus},
    sealed_object::{ContentBinding, Observation, PERMISSION_EXECUTE},
    workspace_memory_gateway::{
        MemoryMethod, MemoryOperationRequest, MemoryOperationState, WorkspaceMemoryAction,
    },
};

use crate::{
    boot_resident_gateway::{
        BootResidentExchangeTransport, BootResidentGatewayAdapter, WorkspaceMemoryExchangeFailure,
    },
    capability::{
        HandleTable, HandleTableSnapshotId, ObjectRef, ReservedSourceHandle, SourceProducerKey,
    },
    fault::{PreparedCacheWritePage, ResidentPageAuthority},
    lifecycle::LifecycleEpoch,
};

#[cfg(test)]
#[path = "objects_sealed_tests.rs"]
pub(crate) mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SourceId {
    pub slot: u32,
    pub generation: u32,
}

impl SourceId {
    pub(crate) const fn identity(self) -> u64 {
        (self.generation as u64) << 32 | self.slot as u64
    }

    pub(crate) fn from_identity(identity: u64) -> Result<Self, KernelStatus> {
        let generation = (identity >> 32) as u32;
        if generation == 0 || u64::from(generation) > shared::kernel_abi::RawHandle::GENERATION_MASK
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(Self {
            slot: identity as u32,
            generation,
        })
    }

    pub(crate) const fn object(self) -> crate::capability::ObjectRef {
        crate::capability::ObjectRef {
            kind: HandleType::Source,
            slot: self.slot,
            generation: self.generation,
        }
    }

    pub(crate) fn from_object(object: crate::capability::ObjectRef) -> Result<Self, KernelStatus> {
        if object.kind != HandleType::Source {
            return Err(KernelStatus::WrongHandleType);
        }
        Ok(Self {
            slot: object.slot,
            generation: object.generation,
        })
    }

    pub(crate) const fn revocation(self) -> RevocationStamp {
        // The original generational identity is the revocation domain. Closing denies new
        // uses; retirement advances generation, so no separate revocation counter is needed.
        RevocationStamp::new((self.slot as u64) << 32 | self.generation as u64, 1)
    }
}

/// Read-only witness from this original owner, never a handle or a replacement token. It binds
/// both the canonical table and every matching Source's immutable identity/creation. The
/// physical journal stays solely in Source; revalidation proves its allowed phase and owner.
#[derive(PartialEq, Eq)]
pub(crate) struct SourceD90Coverage {
    producer: SourceProducerKey,
    table: HandleTableSnapshotId,
    sources: [u8; 32],
}

impl SourceD90Coverage {
    pub(crate) fn validate_table(
        &self,
        table: HandleTableSnapshotId,
        process: ObjectRef,
        epoch: LifecycleEpoch,
    ) -> Result<(), KernelStatus> {
        if self.table != table
            || self.producer.process != process
            || self.producer.lifecycle_epoch != epoch.raw()
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }
}

/// The first publication owns exactly one reference. Replaying a state observation cannot
/// recreate this token after its reference has entered a real table or IPC result escrow.
#[must_use = "the initial source reference must enter its pre-reserved owner or be released"]
pub(crate) struct OwnedSourceReference {
    pub id: SourceId,
    pub reservation: ReservedSourceHandle,
}

/// The actual Package incarnation, not a second AS attachment or a caller-supplied owner tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PackageKeeper {
    pub process: ObjectRef,
    pub lifecycle_epoch: LifecycleEpoch,
}

/// Creation facts come from the current-MM/received-Package composite. A naked binding or HS
/// receipt cannot allocate this record; its caller must finish that composite before entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Creation {
    pub producer: SourceProducerKey,
    pub keeper: PackageKeeper,
    pub content: ContentBinding,
    pub virtual_reservation: MemoryOperationRequest,
    pub residency: MemoryOperationRequest,
}

impl Creation {
    pub(crate) fn validate(self) -> Result<(), KernelStatus> {
        self.producer.validate()?;
        self.content.validate()?;
        let virtual_request = self.virtual_reservation;
        let resident = self.residency;
        if self.producer.operation_id != resident.operation_id
            || self.producer.boot_generation != resident.boot_generation
            || self.keeper.process.kind != shared::kernel_abi::HandleType::Process
            || self.keeper.process.generation == 0
            || self.content.byte_length
                > shared::system_boot::PACKAGE_CONTENT_QUERY_MAX_CLOSURE_BYTES
            || !matches!(virtual_request.method, MemoryMethod::VirtualReserve { .. })
            || resident.method
                != (MemoryMethod::CacheResident {
                    execute: self.content.maximum_permissions & PERMISSION_EXECUTE != 0,
                })
            || virtual_request.operation_id >= resident.operation_id
            || virtual_request.range.base_page != 0
            || resident.range.base_page != 0
            || virtual_request.range != resident.range
            || resident.range.page_count != self.content.page_count()
            || (MemoryOperationRequest {
                operation_id: resident.operation_id,
                method: resident.method,
                ..virtual_request
            }) != resident
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        shared::workspace_memory_gateway::WorkspaceMemoryPage::request(
            shared::workspace_memory_gateway::WorkspaceMemoryAction::Prepare,
            virtual_request,
        )
        .map_err(|_| KernelStatus::InvalidDescriptor)?;
        shared::workspace_memory_gateway::WorkspaceMemoryPage::request(
            shared::workspace_memory_gateway::WorkspaceMemoryAction::Prepare,
            resident,
        )
        .map_err(|_| KernelStatus::InvalidDescriptor)?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Building,
    Sealing,
    Sealed,
    Closing,
    PhysicallyClosed,
}

/// Replay intent and consumed transport facts for the two original HS operations. This is
/// source custody, not another allocator: operation/object/mapping IDs come from MM's existing
/// global namespace, and all charges/backing remain in the original HS journal/resident arena.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BackingCustody {
    Unsent,
    /// Original phase-aware HS rejection proves no exact record. This is terminal and cannot
    /// be turned back into a later Prepare when capacity returns.
    Absent,
    Prepare,
    Prepared,
    Commit,
    Committed,
    Abort,
    Aborted,
    Release,
    Released,
    Acknowledge,
    Acknowledged,
}

pub(crate) enum GatewayAction<'a> {
    Provision,
    Write { page_index: u64, bytes: &'a [u8] },
    Seal,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BusinessCustody {
    None,
    Waiting,
    Acknowledged,
}

struct Source {
    generation: u32,
    creation: Creation,
    phase: Phase,
    references: u32,
    keeper_reference: bool,
    // An accepted ACK can have a lost result. Keep its exact Source until a fully preflighted
    // later admission proves the live MM received success, or original MM D90 ends the journal.
    // Neither transition declares a physical terminal or changes HS/RP custody.
    business_custody: BusinessCustody,
    reservation: Option<ReservedSourceHandle>,
    // The original object domain/length/bytes is accumulated once for each original page
    // intent. Page-local Writing/Written and digest remain solely in the resident arena.
    object_hash: blake3::Hasher,
    hashed_pages: u64,
    virtual_custody: BackingCustody,
    cache_custody: BackingCustody,
    cache_reserved: bool,
}

enum Slot {
    Vacant { next_generation: u32 },
    Occupied(Source),
    Retired,
}

/// An immediate proof under the live composite gate, not another Source or business journal.
/// The MemoryControl caller authenticates the complete Package admission before preparation.
#[derive(PartialEq, Eq)]
pub(crate) struct PreparedFactoryBirth {
    creation: Creation,
    table: HandleTableSnapshotId,
    selected: SourceId,
}

pub(super) struct SealedObjects<const SOURCES: usize> {
    slots: [Slot; SOURCES],
}

impl<const SOURCES: usize> SealedObjects<SOURCES> {
    pub(super) const fn new() -> Self {
        Self {
            slots: [const { Slot::Vacant { next_generation: 1 } }; SOURCES],
        }
    }

    pub(super) fn init_in_place(out: &mut MaybeUninit<Self>) {
        let this = out.as_mut_ptr();
        // SAFETY: locate the actual field without assuming a repr(Rust) offset. Each element
        // is written once under this exclusive uninitialized borrow before publication.
        let slots = unsafe { core::ptr::addr_of_mut!((*this).slots).cast::<Slot>() };
        for index in 0..SOURCES {
            unsafe {
                slots.add(index).write(Slot::Vacant { next_generation: 1 });
            }
        }
    }

    /// Reserve metadata before the first physical effect. Exact replay finds this same record;
    /// object or operation identity drift cannot allocate a second owner.
    pub(super) fn find_creation(
        &self,
        creation: Creation,
    ) -> Result<Option<SourceId>, KernelStatus> {
        creation.validate()?;
        for (index, slot) in self.slots.iter().enumerate() {
            let Slot::Occupied(source) = slot else {
                continue;
            };
            if source.creation.residency == creation.residency {
                if source.creation != creation {
                    return Err(KernelStatus::OperationDenied);
                }
                if matches!(source.phase, Phase::Closing | Phase::PhysicallyClosed) {
                    return Err(KernelStatus::AlreadyCompleted);
                }
                return Ok(Some(SourceId {
                    slot: index as u32,
                    generation: source.generation,
                }));
            }
            let held = source.creation.residency;
            let held_operations = [
                source.creation.virtual_reservation.operation_id,
                held.operation_id,
            ];
            let proposed_operations = [
                creation.virtual_reservation.operation_id,
                creation.residency.operation_id,
            ];
            if held.boot_generation == creation.residency.boot_generation
                && (held.object == creation.residency.object
                    || held_operations
                        .iter()
                        .any(|operation| proposed_operations.contains(operation)))
            {
                return Err(KernelStatus::OperationDenied);
            }
        }
        Ok(None)
    }

    pub(super) fn begin(
        &mut self,
        creation: Creation,
        reservation: ReservedSourceHandle,
    ) -> Result<SourceId, (KernelStatus, ReservedSourceHandle)> {
        let preflight = (|| {
            if self.find_creation(creation)?.is_some() {
                return Err(KernelStatus::AlreadyCompleted);
            }
            if reservation.producer() != creation.producer {
                return Err(KernelStatus::StalePermit);
            }
            let (index, next_generation) = self
                .slots
                .iter()
                .enumerate()
                .find_map(|(i, slot)| {
                    if let Slot::Vacant { next_generation } = slot {
                        Some((i, *next_generation))
                    } else {
                        None
                    }
                })
                .ok_or(KernelStatus::ResourceExhausted)?;
            Ok((index, next_generation))
        })();
        let (index, next_generation) = match preflight {
            Ok(selected) => selected,
            Err(status) => return Err((status, reservation)),
        };
        let mut object_hash = blake3::Hasher::new();
        object_hash.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
        object_hash.update(&creation.content.byte_length.to_le_bytes());
        self.slots[index] = Slot::Occupied(Source {
            generation: next_generation,
            creation,
            phase: Phase::Building,
            references: 0,
            keeper_reference: false,
            business_custody: BusinessCustody::None,
            reservation: Some(reservation),
            object_hash,
            hashed_pages: 0,
            virtual_custody: BackingCustody::Unsent,
            cache_custody: BackingCustody::Unsent,
            cache_reserved: false,
        });
        Ok(SourceId {
            slot: index as u32,
            generation: next_generation,
        })
    }

    fn retirement_fenced_by(source: &Source, creation: Creation) -> bool {
        let old = source.creation.producer;
        let new = creation.producer;
        source.phase == Phase::PhysicallyClosed
            && source.references == 0
            && source.business_custody == BusinessCustody::Acknowledged
            && old.boot_generation == new.boot_generation
            && old.control == new.control
            && old.control_epoch == new.control_epoch
            && old.process == new.process
            && old.lifecycle_epoch == new.lifecycle_epoch
            && old.operation_id < creation.virtual_reservation.operation_id
    }

    pub(super) fn prepare_factory_birth<const H: usize>(
        &self,
        creation: Creation,
        table: &HandleTable<H>,
    ) -> Result<PreparedFactoryBirth, KernelStatus> {
        if self.find_creation(creation)?.is_some() {
            return Err(KernelStatus::AlreadyCompleted);
        }
        table.validate_new_source_producer(creation.producer)?;
        self.validate_factory_admission_order(creation.producer)?;
        let mut can_reserve_handle = table.available() != 0;
        let mut selected = None;
        for (index, slot) in self.slots.iter().enumerate() {
            let next_generation = match slot {
                Slot::Vacant { next_generation } => Some(*next_generation),
                Slot::Occupied(source) if Self::retirement_fenced_by(source, creation) => {
                    if let Some(token) = &source.reservation {
                        table.validate_source_handle_reservation(token)?;
                        can_reserve_handle = true;
                    }
                    source.generation.checked_add(1).filter(|generation| {
                        u64::from(*generation) <= shared::kernel_abi::RawHandle::GENERATION_MASK
                    })
                }
                _ => None,
            };
            if selected.is_none() {
                selected = next_generation.map(|generation| SourceId {
                    slot: index as u32,
                    generation,
                });
            }
        }
        let selected = selected.ok_or(KernelStatus::ResourceExhausted)?;
        if !can_reserve_handle {
            return Err(KernelStatus::HandleTableFull);
        }
        Ok(PreparedFactoryBirth {
            creation,
            table: table.snapshot_id(),
            selected,
        })
    }

    pub(super) fn validate_factory_admission_order(
        &self,
        producer: SourceProducerKey,
    ) -> Result<(), KernelStatus> {
        producer.validate()?;
        for slot in &self.slots {
            if let Slot::Occupied(source) = slot {
                if source.phase == Phase::PhysicallyClosed
                    && source.business_custody == BusinessCustody::Waiting
                    && source.creation.producer
                        == (SourceProducerKey {
                            operation_id: source.creation.producer.operation_id,
                            ..producer
                        })
                {
                    return Err(KernelStatus::WouldBlock);
                }
            }
        }
        Ok(())
    }

    pub(super) fn revalidate_factory_birth<const H: usize>(
        &self,
        table: &HandleTable<H>,
        prepared: &PreparedFactoryBirth,
    ) -> Result<(), KernelStatus> {
        if self.prepare_factory_birth(prepared.creation, table)? != *prepared {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// The caller retains the complete current-MM/Package admission gate through this commit.
    /// All old ACKed tokens and both capacities were checked before the first retirement.
    pub(super) fn commit_factory_birth<const H: usize>(
        &mut self,
        table: &mut HandleTable<H>,
        prepared: PreparedFactoryBirth,
    ) -> SourceId {
        self.revalidate_factory_birth(table, &prepared)
            .expect("factory admission revalidates before its first effect");
        for index in 0..SOURCES {
            let id = match &self.slots[index] {
                Slot::Occupied(source) if Self::retirement_fenced_by(source, prepared.creation) => {
                    SourceId {
                        slot: index as u32,
                        generation: source.generation,
                    }
                }
                _ => continue,
            };
            self.source_mut(id).unwrap().business_custody = BusinessCustody::None;
            if let Some(token) = self.cancelled_reservation(id).unwrap() {
                table.cancel_source_handle_reservation(token);
            }
            self.retire(id).unwrap();
        }
        let reservation = table
            .reserve_source_handle(prepared.creation.producer)
            .expect("factory admission fixed the original table capacity and producer");
        let id = self
            .begin(prepared.creation, reservation)
            .unwrap_or_else(|_| panic!("factory admission fixed the original Source capacity"));
        assert_eq!(id, prepared.selected);
        self.register_business_custody(id).unwrap();
        id
    }

    fn source(&self, id: SourceId) -> Result<&Source, KernelStatus> {
        match self.slots.get(id.slot as usize) {
            Some(Slot::Occupied(source)) if source.generation == id.generation => Ok(source),
            _ => Err(KernelStatus::StaleHandle),
        }
    }

    fn source_mut(&mut self, id: SourceId) -> Result<&mut Source, KernelStatus> {
        match self.slots.get_mut(id.slot as usize) {
            Some(Slot::Occupied(source)) if source.generation == id.generation => Ok(source),
            _ => Err(KernelStatus::StaleHandle),
        }
    }

    pub(super) fn creation(&self, id: SourceId) -> Result<Creation, KernelStatus> {
        Ok(self.source(id)?.creation)
    }

    pub(super) fn find_factory_producer(
        &self,
        producer: SourceProducerKey,
    ) -> Result<Option<SourceId>, KernelStatus> {
        producer.validate()?;
        for (index, slot) in self.slots.iter().enumerate() {
            let Slot::Occupied(source) = slot else {
                continue;
            };
            if source.creation.producer == producer {
                return Ok(Some(SourceId {
                    slot: index as u32,
                    generation: source.generation,
                }));
            }
            if source.creation.producer.boot_generation == producer.boot_generation
                && [
                    source.creation.virtual_reservation.operation_id,
                    source.creation.residency.operation_id,
                ]
                .contains(&producer.operation_id)
            {
                return Err(KernelStatus::StalePermit);
            }
        }
        Ok(None)
    }

    pub(super) fn factory_state(
        &self,
        id: SourceId,
    ) -> Result<shared::memory_service::MmSourceFactoryState, KernelStatus> {
        use shared::memory_service::MmSourceFactoryState as State;
        Ok(match self.source(id)?.phase {
            Phase::Building => State::Building,
            Phase::Sealing => State::Sealing,
            Phase::Sealed => State::Sealed,
            Phase::Closing => State::Closing,
            Phase::PhysicallyClosed => State::Closed,
        })
    }

    pub(super) fn register_business_custody(&mut self, id: SourceId) -> Result<(), KernelStatus> {
        let source = self.source_mut(id)?;
        if source.phase != Phase::Building || source.references != 0 {
            return Err(KernelStatus::WrongState);
        }
        source.business_custody = BusinessCustody::Waiting;
        Ok(())
    }

    pub(super) fn business_pending(&self, id: SourceId) -> Result<bool, KernelStatus> {
        Ok(self.source(id)?.business_custody != BusinessCustody::None)
    }

    pub(super) fn acknowledge_business(&mut self, id: SourceId) -> Result<(), KernelStatus> {
        let source = self.source_mut(id)?;
        if source.phase != Phase::PhysicallyClosed
            || source.references != 0
            || source.business_custody == BusinessCustody::None
        {
            return Err(KernelStatus::WrongState);
        }
        source.business_custody = BusinessCustody::Acknowledged;
        Ok(())
    }

    /// Invoked only after original MM D90 commits this exact lifecycle fact. This does not
    /// declare a physical terminal or refund a fee; the dead Native journal can no longer ACK.
    pub(super) fn business_owner_terminated(&mut self, fact: &crate::lifecycle::TerminationFact) {
        for slot in &mut self.slots {
            if let Slot::Occupied(source) = slot {
                if source.creation.producer.process == fact.process
                    && source.creation.producer.lifecycle_epoch == fact.lifecycle_epoch.raw()
                {
                    source.business_custody = BusinessCustody::None;
                }
            }
        }
    }

    #[inline(never)]
    pub(super) fn prepare_mm_death<const H: usize>(
        &self,
        active: crate::memory_control::ActiveMemoryControlFact,
        table: &HandleTable<H>,
        mut validate: impl FnMut(SourceId) -> Result<(), KernelStatus>,
    ) -> Result<Option<SourceD90Coverage>, KernelStatus> {
        let mut producer = None;
        let mut count = 0;
        let mut hash = blake3::Hasher::new();
        hash.update(b"ScriptOS.Source.MMDeath.v1\0");
        for (index, slot) in self.slots.iter().enumerate() {
            let Slot::Occupied(source) = slot else {
                continue;
            };
            let creation = source.creation;
            if creation.producer.process != active.start().process {
                continue;
            }
            // Adopted references have left cap-free capacity staging. An escaped initial
            // token still leaves SourceReserved in the table and fails full coverage below.
            let Some(token) = source.reservation.as_ref() else {
                continue;
            };
            creation.validate()?;
            let key = creation.producer;
            if key.boot_generation != active.generation().raw()
                || key.control != active.object()
                || key.control_epoch != active.control_epoch()
                || key.lifecycle_epoch != active.start().lifecycle_epoch.raw()
                || source.references != 0
                || source.phase == Phase::Sealed
            {
                return Err(KernelStatus::StalePermit);
            }
            if token.producer() != key {
                return Err(KernelStatus::StalePermit);
            }
            table.validate_source_handle_reservation(token)?;
            let id = SourceId {
                slot: index as u32,
                generation: source.generation,
            };
            validate(id)?;
            producer.get_or_insert(key);
            count += 1;
            hash.update(&id.slot.to_le_bytes());
            hash.update(&id.generation.to_le_bytes());
            hash.update(&creation.keeper.process.slot.to_le_bytes());
            hash.update(&creation.keeper.process.generation.to_le_bytes());
            hash.update(&creation.keeper.lifecycle_epoch.raw().to_le_bytes());
            let mut content = [0; shared::sealed_object::CONTENT_BINDING_BYTES];
            creation.content.encode(&mut content)?;
            hash.update(&content);
            for request in [creation.virtual_reservation, creation.residency] {
                hash.update(
                    &shared::workspace_memory_gateway::WorkspaceMemoryPage::request(
                        WorkspaceMemoryAction::Prepare,
                        request,
                    )
                    .map_err(|_| KernelStatus::InvalidDescriptor)?
                    .message_digest(),
                );
            }
        }
        if count != table.source_reservation_count() {
            return Err(KernelStatus::StalePermit);
        }
        Ok(producer.map(|producer| SourceD90Coverage {
            producer,
            table: table.snapshot_id(),
            sources: *hash.finalize().as_bytes(),
        }))
    }

    pub(super) fn commit_mm_death(&mut self, coverage: &SourceD90Coverage) {
        for slot in &mut self.slots {
            if let Slot::Occupied(source) = slot {
                if source.creation.producer.process == coverage.producer.process
                    && source.reservation.is_some()
                {
                    assert_eq!(source.references, 0);
                    assert!(source.reservation.is_some());
                    if source.phase != Phase::PhysicallyClosed {
                        source.phase = Phase::Closing;
                    }
                }
            }
        }
    }

    pub(super) fn generation_complete(&self, generation: u64) -> bool {
        !self.slots.iter().any(|slot| {
            matches!(slot,
            Slot::Occupied(source) if source.creation.producer.boot_generation == generation)
        })
    }

    /// Consume the original intent before HS copy. Unknown never hashes a replacement body or
    /// hashes the same body twice. The supplied intent already belongs to a real resident slot.
    pub(super) fn hash_page(
        &mut self,
        id: SourceId,
        intent: &PreparedCacheWritePage,
        bytes: &[u8],
    ) -> Result<(), KernelStatus> {
        let source = self.source_mut(id)?;
        let page_index = intent.reserved().page_index();
        if source.phase != Phase::Building
            || intent.reserved().request() != source.creation.residency
            || bytes.len() != source.creation.content.page_bytes(page_index)?
            || intent.bytes() != bytes.len() as u64
            || intent.digest() != shared::workspace_memory_gateway::cache_page_write_digest(bytes)
            || page_index > source.hashed_pages
        {
            return Err(KernelStatus::OperationDenied);
        }
        if page_index == source.hashed_pages {
            source.object_hash.update(bytes);
            source.hashed_pages += 1;
        }
        // Earlier pages can replay only through the original immutable resident intent.
        Ok(())
    }

    pub(super) fn prepare_seal<const P: usize, const A: usize>(
        &mut self,
        id: SourceId,
        resident: &ResidentPageAuthority<P, A>,
    ) -> Result<(), KernelStatus> {
        let source = self.source_mut(id)?;
        if !matches!(
            source.phase,
            Phase::Building | Phase::Sealing | Phase::Sealed
        ) {
            return Err(KernelStatus::WrongState);
        }
        if source.hashed_pages != source.creation.content.page_count()
            || source.object_hash.finalize().as_bytes() != &source.creation.content.object_hash
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        resident.validate_cache_contents(
            source.creation.residency,
            source.creation.content.byte_length,
        )?;
        if source.phase == Phase::Building {
            source.phase = Phase::Sealing;
        }
        Ok(())
    }

    pub(super) fn publish<const P: usize, const A: usize>(
        &mut self,
        id: SourceId,
        resident: &ResidentPageAuthority<P, A>,
    ) -> Result<OwnedSourceReference, KernelStatus> {
        self.prepare_seal(id, resident)?;
        let source = self.source_mut(id)?;
        if source.phase == Phase::Sealed {
            return Err(KernelStatus::AlreadyCompleted);
        }
        for page in 0..source.creation.content.page_count() {
            if resident.cache_backing(source.creation.residency, page)?.2
                != MemoryOperationState::Sealed
            {
                return Err(KernelStatus::WouldBlock);
            }
        }
        source.phase = Phase::Sealed;
        source.references = 1;
        Ok(OwnedSourceReference {
            id,
            reservation: source
                .reservation
                .take()
                .expect("the original MM producer reserved this publication"),
        })
    }

    pub(super) fn observation(&self, id: SourceId) -> Result<Observation, KernelStatus> {
        let source = self.source(id)?;
        if source.phase != Phase::Sealed || source.references == 0 {
            return Err(KernelStatus::WrongState);
        }
        Ok(Observation {
            content: source.creation.content,
            seal_generation: source.creation.residency.operation_id,
        })
    }

    pub(super) fn publication_reservation(
        &self,
        id: SourceId,
    ) -> Result<&ReservedSourceHandle, KernelStatus> {
        let source = self.source(id)?;
        if !matches!(source.phase, Phase::Building | Phase::Sealing)
            || source.references != 0
            || source.keeper_reference
        {
            return Err(KernelStatus::WrongState);
        }
        source.reservation.as_ref().ok_or(KernelStatus::StalePermit)
    }

    pub(super) fn commit_keeper_reference(&mut self, id: SourceId) {
        let source = self
            .source_mut(id)
            .expect("publication fixed original Source generation");
        assert_eq!(source.phase, Phase::Sealed);
        assert_eq!(source.references, 1);
        assert!(!source.keeper_reference && source.reservation.is_none());
        source.references = 2;
        source.keeper_reference = true;
    }

    pub(super) fn current_revocation(&self, id: SourceId) -> Result<RevocationStamp, KernelStatus> {
        self.observation(id)?;
        Ok(id.revocation())
    }

    pub(super) fn retain(&mut self, id: SourceId) -> Result<(), KernelStatus> {
        let source = self.source_mut(id)?;
        if source.phase != Phase::Sealed || source.references == 0 {
            return Err(KernelStatus::WrongState);
        }
        source.references = source
            .references
            .checked_add(1)
            .ok_or(KernelStatus::ResourceExhausted)?;
        Ok(())
    }

    pub(super) fn preflight_release(&self, id: SourceId, count: u32) -> Result<(), KernelStatus> {
        let source = self.source(id)?;
        if count == 0 || count > source.references - u32::from(source.keeper_reference) {
            return Err(KernelStatus::WrongState);
        }
        Ok(())
    }

    pub(super) fn release(&mut self, id: SourceId) {
        let source = self
            .source_mut(id)
            .expect("the original table consumes an exact source reference");
        assert!(source.references > u32::from(source.keeper_reference));
        source.references -= 1;
        if source.references == 0 {
            source.phase = Phase::Closing;
        }
    }

    pub(super) fn close_keeper(&mut self, keeper: PackageKeeper) -> bool {
        let mut changed = false;
        for slot in &mut self.slots {
            if let Slot::Occupied(source) = slot {
                if source.creation.keeper == keeper && source.phase != Phase::PhysicallyClosed {
                    // No new references/use after producer death; existing refs must still drain.
                    changed |= source.phase != Phase::Closing || source.keeper_reference;
                    source.phase = Phase::Closing;
                    if source.keeper_reference {
                        assert!(source.references != 0);
                        source.references -= 1;
                        source.keeper_reference = false;
                    }
                }
            }
        }
        changed
    }

    pub(super) fn cancel_build(&mut self, id: SourceId) -> Result<(), KernelStatus> {
        let source = self.source_mut(id)?;
        if !matches!(
            source.phase,
            Phase::Building | Phase::Sealing | Phase::Closing
        ) || source.references != 0
        {
            return Err(KernelStatus::WrongState);
        }
        source.phase = Phase::Closing;
        Ok(())
    }

    pub(super) fn preflight_factory_cancel(&self, id: SourceId) -> Result<bool, KernelStatus> {
        let source = self.source(id)?;
        match source.phase {
            Phase::Building | Phase::Sealing | Phase::Closing | Phase::PhysicallyClosed
                if source.references == 0 =>
            {
                Ok(false)
            }
            Phase::Sealed if source.keeper_reference && source.references == 2 => Ok(true),
            Phase::Sealed if source.keeper_reference && source.references == 1 => Ok(false),
            // Other consumers or result escrow retain their backing and reference lifetime.
            _ => Err(KernelStatus::WouldBlock),
        }
    }

    pub(super) fn commit_factory_cancel(&mut self, id: SourceId) {
        let source = self
            .source_mut(id)
            .expect("factory cancellation fixed its original owner");
        if source.keeper_reference {
            assert_eq!(source.references, 1);
            source.keeper_reference = false;
            source.references = 0;
        }
        assert_eq!(source.references, 0);
        if source.phase != Phase::PhysicallyClosed {
            source.phase = Phase::Closing;
        }
    }

    pub(super) fn next_closure(&self) -> Option<SourceId> {
        self.slots.iter().enumerate().find_map(|(index, slot)| {
            if let Slot::Occupied(source) = slot {
                if matches!(source.phase, Phase::Closing | Phase::PhysicallyClosed)
                    && source.references == 0
                    && (source.phase != Phase::PhysicallyClosed
                        || source.business_custody == BusinessCustody::None)
                {
                    return Some(SourceId {
                        slot: index as u32,
                        generation: source.generation,
                    });
                }
            }
            None
        })
    }

    /// The production composite must authenticate Active MM and the original Package request
    /// before entry. The actual adapter supplies every physical fact; no caller-provided state
    /// or boolean can mark this closed.
    pub(super) fn drive<
        T: BootResidentExchangeTransport,
        const S: usize,
        const P: usize,
        const A: usize,
    >(
        &mut self,
        id: SourceId,
        action: GatewayAction<'_>,
        resident: &mut ResidentPageAuthority<P, A>,
        gateway: &mut BootResidentGatewayAdapter<T, S>,
    ) -> Result<Option<OwnedSourceReference>, WorkspaceMemoryExchangeFailure> {
        use WorkspaceMemoryExchangeFailure::NotSent;
        match action {
            GatewayAction::Provision => {
                let source = self.source_mut(id).map_err(NotSent)?;
                if source.phase != Phase::Building || source.references != 0 {
                    return Err(NotSent(KernelStatus::WrongState));
                }
                // Reserve the full original local arena before the first physical charge.
                if !source.cache_reserved {
                    resident
                        .reserve_cache_pages(source.creation.residency)
                        .map_err(NotSent)?;
                    source.cache_reserved = true;
                }
                if let Err(error) = provision_backing(
                    &mut source.virtual_custody,
                    source.creation.virtual_reservation,
                    gateway,
                ) {
                    if source.virtual_custody == BackingCustody::Absent {
                        source.phase = Phase::Closing;
                    }
                    return Err(error);
                }
                if let Err(error) = provision_backing(
                    &mut source.cache_custody,
                    source.creation.residency,
                    gateway,
                ) {
                    if source.cache_custody == BackingCustody::Absent {
                        source.phase = Phase::Closing;
                    }
                    return Err(error);
                }
                for page in 0..source.creation.content.page_count() {
                    match resident.cache_backing(source.creation.residency, page) {
                        Ok((_, _, MemoryOperationState::Committed)) => continue,
                        Err(KernelStatus::WouldBlock) => {}
                        Ok(_) => return Err(NotSent(KernelStatus::WrongState)),
                        Err(error) => return Err(NotSent(error)),
                    }
                    let reserved = resident
                        .reserved_cache_page(source.creation.residency, page)
                        .map_err(NotSent)?;
                    let receipt = gateway.materialize_cache_page(reserved)?;
                    resident
                        .bind_cache_backing(receipt)
                        .map_err(|_| WorkspaceMemoryExchangeFailure::Uncertain)?;
                }
                Ok(None)
            }
            GatewayAction::Write { page_index, bytes } => {
                let source = self.source(id).map_err(NotSent)?;
                // This preflight precedes the resident write-intent mutation. Hash state and
                // resident intent cannot advance on an out-of-order or wrong-size page.
                if source.phase != Phase::Building
                    || source.virtual_custody != BackingCustody::Committed
                    || source.cache_custody != BackingCustody::Committed
                    || page_index > source.hashed_pages
                    || bytes.len()
                        != source
                            .creation
                            .content
                            .page_bytes(page_index)
                            .map_err(NotSent)?
                {
                    return Err(NotSent(KernelStatus::OperationDenied));
                }
                let request = source.creation.residency;
                let write = resident
                    .prepare_cache_write_page(request, page_index, bytes)
                    .map_err(NotSent)?;
                self.hash_page(id, &write, bytes).map_err(NotSent)?;
                let receipt = gateway.write_cache_page(write, bytes)?;
                resident
                    .consume_cache_write(receipt)
                    .map_err(|_| WorkspaceMemoryExchangeFailure::Uncertain)?;
                Ok(None)
            }
            GatewayAction::Seal => {
                if self.source(id).map_err(NotSent)?.phase == Phase::Sealed {
                    return Err(NotSent(KernelStatus::AlreadyCompleted));
                }
                self.prepare_seal(id, resident).map_err(NotSent)?;
                let request = self.creation(id).map_err(NotSent)?.residency;
                let reserved = resident
                    .reserved_cache_operation(request)
                    .map_err(NotSent)?;
                let receipt =
                    gateway.exchange_cache_operation(WorkspaceMemoryAction::Seal, reserved)?;
                resident
                    .consume_cache_seal(receipt)
                    .map_err(|_| WorkspaceMemoryExchangeFailure::Uncertain)?;
                self.publish(id, resident).map(Some).map_err(NotSent)
            }
            GatewayAction::Close => {
                let source = self.source_mut(id).map_err(NotSent)?;
                if source.phase == Phase::PhysicallyClosed {
                    return Ok(None);
                }
                if source.phase != Phase::Closing {
                    return Err(NotSent(KernelStatus::WrongState));
                }
                // Keeper closure revokes new use; existing consumer references still drain.
                if source.references != 0 {
                    return Err(NotSent(KernelStatus::WouldBlock));
                }
                if let Err(error) = resolve_prepare_or_commit(
                    &mut source.cache_custody,
                    source.creation.residency,
                    gateway,
                ) {
                    if source.cache_custody != BackingCustody::Absent {
                        return Err(error);
                    }
                }
                if matches!(
                    source.cache_custody,
                    BackingCustody::Unsent | BackingCustody::Absent
                ) {
                    if source.cache_reserved {
                        resident
                            .cancel_absent_cache_reservation(source.creation.residency)
                            .map_err(NotSent)?;
                        source.cache_reserved = false;
                    }
                } else {
                    close_cache_backing(
                        &mut source.cache_custody,
                        source.creation.residency,
                        resident,
                        gateway,
                    )?;
                    if source.cache_custody == BackingCustody::Acknowledged {
                        source.cache_reserved = false;
                    }
                }
                close_virtual_backing(
                    &mut source.virtual_custody,
                    source.creation.virtual_reservation,
                    gateway,
                )?;
                if !matches!(
                    source.cache_custody,
                    BackingCustody::Unsent | BackingCustody::Absent | BackingCustody::Acknowledged
                ) || !matches!(
                    source.virtual_custody,
                    BackingCustody::Unsent | BackingCustody::Absent | BackingCustody::Acknowledged
                ) || source.cache_reserved
                {
                    return Err(WorkspaceMemoryExchangeFailure::Uncertain);
                }
                // Cache ACK has consumed the exact old RP generations, or no HS cache request
                // was ever sent (or Prepare was proven absent) and local reservations were
                // rolled back. Virtual ACK or original absence proof
                // follows the actual terminal; elapsed time and generic Close never reach here.
                source.phase = Phase::PhysicallyClosed;
                Ok(None)
            }
        }
    }

    pub(super) fn retire(&mut self, id: SourceId) -> Result<(), KernelStatus> {
        if self.source(id)?.phase != Phase::PhysicallyClosed
            || self.source(id)?.reservation.is_some()
            || self.source(id)?.business_custody != BusinessCustody::None
        {
            return Err(KernelStatus::WrongState);
        }
        self.slots[id.slot as usize] = match id.generation.checked_add(1) {
            Some(next_generation)
                if next_generation as u64 <= shared::kernel_abi::RawHandle::GENERATION_MASK =>
            {
                Slot::Vacant { next_generation }
            }
            Some(_) => Slot::Retired,
            None => Slot::Retired,
        };
        Ok(())
    }

    /// The original MM table capacity is released only after both HS operations and RP custody
    /// have reached the physical terminal. Publication has already moved the token to its owner.
    pub(super) fn cancelled_reservation(
        &mut self,
        id: SourceId,
    ) -> Result<Option<ReservedSourceHandle>, KernelStatus> {
        let source = self.source_mut(id)?;
        if source.phase != Phase::PhysicallyClosed
            || source.references != 0
            || source.business_custody != BusinessCustody::None
        {
            return Err(KernelStatus::WrongState);
        }
        Ok(source.reservation.take())
    }

    pub(super) fn preflight_cancelled_reservation<const H: usize>(
        &self,
        id: SourceId,
        table: &crate::capability::HandleTable<H>,
    ) -> Result<(), KernelStatus> {
        let source = self.source(id)?;
        if source.phase != Phase::PhysicallyClosed
            || source.references != 0
            || source.business_custody != BusinessCustody::None
        {
            return Err(KernelStatus::WrongState);
        }
        if let Some(token) = &source.reservation {
            table.validate_source_handle_reservation(token)?;
        }
        Ok(())
    }

    /// Unsent work remains an ordering barrier while creation can still send it. During Close,
    /// only an actual Prepare intent can still be absent at HS and require same-id recovery.
    pub(super) fn prepare_may_be_absent(&self, id: SourceId) -> Result<bool, KernelStatus> {
        let source = self.source(id)?;
        let unsettled = |custody| {
            custody == BackingCustody::Prepare
                || (custody == BackingCustody::Unsent
                    && !matches!(source.phase, Phase::Closing | Phase::PhysicallyClosed))
        };
        Ok(unsettled(source.virtual_custody) || unsettled(source.cache_custody))
    }
}

fn resolve_prepare_or_commit<T: BootResidentExchangeTransport, const S: usize>(
    custody: &mut BackingCustody,
    request: MemoryOperationRequest,
    gateway: &mut BootResidentGatewayAdapter<T, S>,
) -> Result<(), WorkspaceMemoryExchangeFailure> {
    let (action, expected, next) = match *custody {
        BackingCustody::Prepare => (
            WorkspaceMemoryAction::Prepare,
            MemoryOperationState::Prepared,
            BackingCustody::Prepared,
        ),
        BackingCustody::Commit => (
            WorkspaceMemoryAction::Commit,
            MemoryOperationState::Committed,
            BackingCustody::Committed,
        ),
        _ => return Ok(()),
    };
    let state = match gateway.exchange_workspace_memory(action, request) {
        Ok(state) => state,
        Err(error) => {
            if let WorkspaceMemoryExchangeFailure::Rejected(status) = error {
                if action == WorkspaceMemoryAction::Prepare
                    && crate::boot_resident_gateway::prepare_rejection_proves_absence(true, status)
                {
                    *custody = BackingCustody::Absent;
                }
            }
            return Err(error);
        }
    };
    *custody = if state == expected {
        next
    } else if action == WorkspaceMemoryAction::Prepare && state == MemoryOperationState::Committed {
        BackingCustody::Committed
    } else {
        return Err(WorkspaceMemoryExchangeFailure::Uncertain);
    };
    Ok(())
}

fn provision_backing<T: BootResidentExchangeTransport, const S: usize>(
    custody: &mut BackingCustody,
    request: MemoryOperationRequest,
    gateway: &mut BootResidentGatewayAdapter<T, S>,
) -> Result<(), WorkspaceMemoryExchangeFailure> {
    let first_prepare = *custody == BackingCustody::Unsent;
    if first_prepare {
        *custody = BackingCustody::Prepare;
    }
    if let Err(error) = resolve_prepare_or_commit(custody, request, gateway) {
        if first_prepare && matches!(error, WorkspaceMemoryExchangeFailure::NotSent(_)) {
            *custody = BackingCustody::Unsent;
        }
        if let WorkspaceMemoryExchangeFailure::Rejected(status) = error {
            if first_prepare
                && crate::boot_resident_gateway::prepare_rejection_proves_absence(false, status)
            {
                *custody = BackingCustody::Absent;
            }
        }
        return Err(error);
    }
    let first_commit = *custody == BackingCustody::Prepared;
    if first_commit {
        *custody = BackingCustody::Commit;
    }
    if let Err(error) = resolve_prepare_or_commit(custody, request, gateway) {
        if first_commit && matches!(error, WorkspaceMemoryExchangeFailure::NotSent(_)) {
            *custody = BackingCustody::Prepared;
        }
        return Err(error);
    }
    if *custody != BackingCustody::Committed {
        return Err(WorkspaceMemoryExchangeFailure::NotSent(
            KernelStatus::WrongState,
        ));
    }
    Ok(())
}

fn prepare_close(custody: &mut BackingCustody) {
    match *custody {
        BackingCustody::Prepared => *custody = BackingCustody::Abort,
        BackingCustody::Committed => *custody = BackingCustody::Release,
        _ => {}
    }
}

fn close_action(
    custody: BackingCustody,
) -> Option<(WorkspaceMemoryAction, MemoryOperationState, BackingCustody)> {
    match custody {
        BackingCustody::Abort => Some((
            WorkspaceMemoryAction::Abort,
            MemoryOperationState::Aborted,
            BackingCustody::Aborted,
        )),
        BackingCustody::Release => Some((
            WorkspaceMemoryAction::Release,
            MemoryOperationState::Released,
            BackingCustody::Released,
        )),
        BackingCustody::Acknowledge => Some((
            WorkspaceMemoryAction::Acknowledge,
            MemoryOperationState::Acknowledged,
            BackingCustody::Acknowledged,
        )),
        _ => None,
    }
}

fn prepare_ack(custody: &mut BackingCustody) {
    if matches!(*custody, BackingCustody::Aborted | BackingCustody::Released) {
        *custody = BackingCustody::Acknowledge;
    }
}

fn close_cache_backing<
    T: BootResidentExchangeTransport,
    const S: usize,
    const P: usize,
    const A: usize,
>(
    custody: &mut BackingCustody,
    request: MemoryOperationRequest,
    resident: &mut ResidentPageAuthority<P, A>,
    gateway: &mut BootResidentGatewayAdapter<T, S>,
) -> Result<(), WorkspaceMemoryExchangeFailure> {
    use WorkspaceMemoryExchangeFailure::NotSent;
    prepare_close(custody);
    // At most one terminal and its ACK per call; an uncertain exchange preserves its exact
    // action. The original resident owner consumes each receipt before advancing this intent.
    for _ in 0..2 {
        prepare_ack(custody);
        let Some((action, expected, next)) = close_action(*custody) else {
            break;
        };
        let reserved = resident
            .reserved_cache_operation(request)
            .map_err(NotSent)?;
        let receipt = gateway.exchange_cache_operation(action, reserved)?;
        if receipt.state() != expected {
            return Err(WorkspaceMemoryExchangeFailure::Uncertain);
        }
        resident
            .consume_cache_closure(receipt)
            .map_err(|_| WorkspaceMemoryExchangeFailure::Uncertain)?;
        *custody = next;
    }
    Ok(())
}

fn close_virtual_backing<T: BootResidentExchangeTransport, const S: usize>(
    custody: &mut BackingCustody,
    request: MemoryOperationRequest,
    gateway: &mut BootResidentGatewayAdapter<T, S>,
) -> Result<(), WorkspaceMemoryExchangeFailure> {
    if let Err(error) = resolve_prepare_or_commit(custody, request, gateway) {
        if *custody != BackingCustody::Absent {
            return Err(error);
        }
    }
    prepare_close(custody);
    for _ in 0..2 {
        prepare_ack(custody);
        let Some((action, expected, next)) = close_action(*custody) else {
            break;
        };
        if gateway.exchange_workspace_memory(action, request)? != expected {
            return Err(WorkspaceMemoryExchangeFailure::Uncertain);
        }
        *custody = next;
    }
    Ok(())
}
