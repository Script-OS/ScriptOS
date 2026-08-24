//! Kernel-private object domain of the single-generation `BootRootMaterializer`.
//!
//! This module reserves and mints the exact MemoryObject/MappingId/SecurityScope namespace for
//! authenticated BootServiceSet roots. It deliberately cannot create a boot capacity receipt,
//! resident page, PTE, InitialLayoutSeal or Ready fact. The later composite must reserve every
//! lifecycle/page/PTE/audit domain before calling the commit methods here, and must either consume
//! the whole object set into resident root materialization or abort the generation in reverse.

use core::mem::MaybeUninit;

use shared::{
    boot_bundle::MAX_BOOT_ROOTS,
    boot_root::{RootImageMappingKind, MAX_ROOT_IMAGE_MAPPINGS, ROOT_PAGE_BYTES},
    kernel_abi::HandleType,
};

use crate::{
    boot_generation::{BootGenerationBlueprint, BootRootMaterializationSource},
    boot_generation_ledger::BootGenerationMaterialization,
    boot_layout::BootRootLayoutPlan,
    capability::ObjectRef,
    lifecycle::{
        BootGenerationId, BoundExecutionContext, ChargeOwner, ExecutionSubject, MappingId,
        MappingObjectKind, MemoryObjectId, PageShareMode, RootRoleId, SecurityScopeId, WorkspaceId,
    },
};

const OBJECT_SET_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootRootObjectSet v1\0";
const OBJECT_REGISTRY_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootMemoryObjectRegistry v1\0";
const OBJECT_ROLLBACK_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootMemoryObjectRollback v1\0";

pub(crate) const MAX_BOOT_MEMORY_OBJECTS: usize = MAX_BOOT_ROOTS * MAX_ROOT_IMAGE_MAPPINGS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootMaterializerError {
    InvalidGeneration,
    WrongTransaction,
    CapacityExceeded,
    WrongPhase,
    WrongRoot,
    InvalidContext,
    InvalidLayout,
    NamespaceExhausted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootMemoryObjectSource {
    RootImageSlice {
        root_image_digest: [u8; 32],
        source_offset: u64,
        source_bytes: u64,
    },
    ZeroFill,
}

/// Object identity and immutable policy facts allocated before backing pages exist.
///
/// `Reserved` is intentional: this record does not claim that image bytes were copied, a page was
/// zeroed, or immutable content was sealed. The resident composite advances those facts later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootMemoryObjectRecord {
    generation: BootGenerationId,
    root_index: u32,
    role: RootRoleId,
    mapping_index: u32,
    object: MemoryObjectId,
    mapping: MappingId,
    mapping_generation: u32,
    security_scope: SecurityScopeId,
    workspace: WorkspaceId,
    charge_owner: ChargeOwner,
    kind: MappingObjectKind,
    share: PageShareMode,
    page_count: u64,
    base: u64,
    size: u64,
    source: BootMemoryObjectSource,
}

impl BootMemoryObjectRecord {
    pub(crate) const fn object(self) -> MemoryObjectId {
        self.object
    }

    pub(crate) const fn mapping(self) -> MappingId {
        self.mapping
    }

    pub(crate) const fn security_scope(self) -> SecurityScopeId {
        self.security_scope
    }

    pub(crate) const fn root_index(self) -> u32 {
        self.root_index
    }

    pub(crate) const fn mapping_index(self) -> u32 {
        self.mapping_index
    }

    pub(crate) const fn kind(self) -> MappingObjectKind {
        self.kind
    }

    pub(crate) const fn share(self) -> PageShareMode {
        self.share
    }

    pub(crate) const fn source(self) -> BootMemoryObjectSource {
        self.source
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PreparedBootMemoryObject {
    mapping_index: u32,
    kind: MappingObjectKind,
    share: PageShareMode,
    page_count: u64,
    base: u64,
    size: u64,
    source: BootMemoryObjectSource,
}

/// Effect-free per-root object plan. It contains no locally minted object/scope/mapping identity.
pub(crate) struct PreparedBootRootObjects {
    generation: BootGenerationId,
    bundle_digest: [u8; 32],
    root_index: u32,
    role: RootRoleId,
    layout_generation: u32,
    context: BoundExecutionContext,
    mapping_count: u32,
    objects: [Option<PreparedBootMemoryObject>; MAX_ROOT_IMAGE_MAPPINGS],
    digest: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootRootObjectReceipt {
    generation: BootGenerationId,
    root_index: u32,
    role: RootRoleId,
    security_scope: SecurityScopeId,
    first_object_slot: u32,
    object_count: u32,
    object_set_digest: [u8; 32],
}

impl BootRootObjectReceipt {
    pub(crate) const fn security_scope(self) -> SecurityScopeId {
        self.security_scope
    }

    pub(crate) const fn first_object_slot(self) -> u32 {
        self.first_object_slot
    }

    pub(crate) const fn object_count(self) -> u32 {
        self.object_count
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootObjectRegistryReceipt {
    generation: BootGenerationId,
    bundle_digest: [u8; 32],
    object_count: u32,
    root_count: u32,
    next_object_slot: u32,
    object_slot_generation_high_water: u32,
    next_mapping_id: u64,
    next_security_scope_id: u64,
    registry_digest: [u8; 32],
}

impl BootObjectRegistryReceipt {
    pub(crate) const fn object_count(self) -> u32 {
        self.object_count
    }

    pub(crate) const fn registry_digest(self) -> [u8; 32] {
        self.registry_digest
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootObjectRollbackReceipt {
    generation: BootGenerationId,
    bundle_digest: [u8; 32],
    released_objects: u32,
    rollback_digest: [u8; 32],
}

impl BootObjectRollbackReceipt {
    pub(crate) const fn released_objects(self) -> u32 {
        self.released_objects
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BootMaterializerObjectPhase {
    ObjectRegistryOpen,
    ObjectsComplete,
    Retired,
}

/// Single-generation owner of the pre-handoff MemoryObject namespace.
///
/// Root commits are canonical (`root_index` order, then `mapping_index` order), so local identity
/// allocation is deterministic without deriving an identity from either index. The registry is
/// not transferable yet; the typed MM handoff is a later state added only after resident/PTE and
/// lifecycle receipts are part of the same composite.
pub(crate) struct BootRootMaterializer<const OBJECTS: usize = MAX_BOOT_MEMORY_OBJECTS> {
    generation: BootGenerationId,
    blueprint: BootGenerationBlueprint,
    phase: BootMaterializerObjectPhase,
    objects: [Option<BootMemoryObjectRecord>; OBJECTS],
    root_scopes: [Option<SecurityScopeId>; MAX_BOOT_ROOTS],
    root_receipts: [Option<BootRootObjectReceipt>; MAX_BOOT_ROOTS],
    object_count: usize,
    next_root_index: u32,
    next_mapping_id: u64,
    next_security_scope_id: u64,
}

impl<const OBJECTS: usize> BootRootMaterializer<OBJECTS> {
    /// Initialize directly into caller-owned storage to avoid a large boot-stack return value.
    pub(crate) fn init_from_transaction(
        out: &mut MaybeUninit<Self>,
        transaction: &BootGenerationMaterialization<'_, '_>,
    ) -> Result<(), BootMaterializerError> {
        let generation = transaction.generation();
        let blueprint = transaction.blueprint();
        validate_blueprint_capacity::<OBJECTS>(generation, blueprint)?;

        let this = out.as_mut_ptr();
        // SAFETY: every field is written exactly once and no reference to `Self` is formed until
        // all writes complete. Validation above is effect-free, so the error path leaves `out`
        // uninitialized rather than partially live.
        unsafe {
            core::ptr::addr_of_mut!((*this).generation).write(generation);
            core::ptr::addr_of_mut!((*this).blueprint).write(blueprint);
            core::ptr::addr_of_mut!((*this).phase)
                .write(BootMaterializerObjectPhase::ObjectRegistryOpen);
            core::ptr::addr_of_mut!((*this).objects).write([None; OBJECTS]);
            core::ptr::addr_of_mut!((*this).root_scopes).write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).root_receipts).write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).object_count).write(0);
            core::ptr::addr_of_mut!((*this).next_root_index).write(0);
            core::ptr::addr_of_mut!((*this).next_mapping_id).write(1);
            core::ptr::addr_of_mut!((*this).next_security_scope_id).write(1);
        }
        Ok(())
    }

    /// Validate one exact root/source/layout/context without allocating an identity or changing
    /// registry state. This is safe to execute before the cross-domain joint capacity commit.
    pub(crate) fn prepare_root(
        &self,
        transaction: &BootGenerationMaterialization<'_, '_>,
        root_index: usize,
        layout: &BootRootLayoutPlan,
        context: BoundExecutionContext,
    ) -> Result<PreparedBootRootObjects, BootMaterializerError> {
        if self.phase != BootMaterializerObjectPhase::ObjectRegistryOpen {
            return Err(BootMaterializerError::WrongPhase);
        }
        if transaction.generation() != self.generation || transaction.blueprint() != self.blueprint
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        let root = transaction
            .root(root_index)
            .map_err(|_| BootMaterializerError::WrongTransaction)?;
        if root.blueprint
            != self
                .blueprint
                .root(root_index)
                .ok_or(BootMaterializerError::WrongRoot)?
            || root.blueprint.root_index != root_index as u32
            || root.blueprint.role.raw() != root.root_role_id
            || root.image_plan.header().mapping_count != root.blueprint.mapping_count
            || root.execution_context.root_role_id != root.root_role_id
        {
            return Err(BootMaterializerError::WrongRoot);
        }
        if layout.generation() != self.generation
            || layout.root_index() != root.blueprint.root_index
            || layout.role() != root.blueprint.role
            || layout.layout_generation() == 0
        {
            return Err(BootMaterializerError::InvalidLayout);
        }
        validate_context(self.generation, root, context)?;

        let mut objects = [None; MAX_ROOT_IMAGE_MAPPINGS];
        for mapping_index in 0..root.blueprint.mapping_count as usize {
            let signed = root
                .image_plan
                .mapping(mapping_index)
                .map_err(|_| BootMaterializerError::WrongRoot)?;
            let placed = layout
                .mapping(mapping_index)
                .ok_or(BootMaterializerError::InvalidLayout)?;
            if placed.mapping_index() != mapping_index as u32 || placed.mapping() != signed {
                return Err(BootMaterializerError::InvalidLayout);
            }
            let source = match signed.kind {
                RootImageMappingKind::SealedImage | RootImageMappingKind::PrivateImage => {
                    let end = signed
                        .source_offset
                        .checked_add(signed.source_bytes)
                        .ok_or(BootMaterializerError::InvalidLayout)?;
                    if end > root.image_bytes.len() as u64 || signed.source_bytes == 0 {
                        return Err(BootMaterializerError::InvalidLayout);
                    }
                    BootMemoryObjectSource::RootImageSlice {
                        root_image_digest: root.blueprint.root_image_bytes_digest,
                        source_offset: signed.source_offset,
                        source_bytes: signed.source_bytes,
                    }
                }
                RootImageMappingKind::ZeroedPrivate | RootImageMappingKind::Stack => {
                    BootMemoryObjectSource::ZeroFill
                }
            };
            let (kind, share) = object_policy(signed.kind);
            objects[mapping_index] = Some(PreparedBootMemoryObject {
                mapping_index: mapping_index as u32,
                kind,
                share,
                page_count: signed.memory_bytes / ROOT_PAGE_BYTES,
                base: placed.base(),
                size: signed.memory_bytes,
                source,
            });
        }
        let digest = prepared_object_set_digest(
            self.generation,
            self.blueprint.bundle_digest,
            root.blueprint.root_index,
            root.blueprint.role,
            layout.layout_generation(),
            context,
            &objects,
        );
        if digest_is_zero(&digest) {
            return Err(BootMaterializerError::InvalidLayout);
        }
        Ok(PreparedBootRootObjects {
            generation: self.generation,
            bundle_digest: self.blueprint.bundle_digest,
            root_index: root.blueprint.root_index,
            role: root.blueprint.role,
            layout_generation: layout.layout_generation(),
            context,
            mapping_count: root.blueprint.mapping_count,
            objects,
            digest,
        })
    }

    /// Commit the object-domain part after the outer materializer has committed all other exact
    /// capacity reservations. No fallible allocation or validation remains after preflight.
    pub(crate) fn commit_root(
        &mut self,
        prepared: PreparedBootRootObjects,
    ) -> Result<BootRootObjectReceipt, BootMaterializerError> {
        self.preflight_root_commit(&prepared)?;

        let first_object_slot = self.object_count as u32;
        let security_scope = SecurityScopeId::new(self.next_security_scope_id)
            .expect("preflight fixed non-zero security-scope namespace");
        let charge_owner = ChargeOwner {
            subject: prepared.context.subject,
            workspace: prepared.context.workspace,
            package_instance: prepared.context.package_instance,
        };
        for local in 0..prepared.mapping_count as usize {
            let object_plan =
                prepared.objects[local].expect("preflight fixed a complete canonical object plan");
            let slot = self.object_count;
            let object = MemoryObjectId::new(slot as u32, 1)
                .expect("preflight bounded slot and fixed non-zero generation");
            let mapping = MappingId::new(self.next_mapping_id)
                .expect("preflight fixed non-zero mapping namespace");
            self.objects[slot] = Some(BootMemoryObjectRecord {
                generation: prepared.generation,
                root_index: prepared.root_index,
                role: prepared.role,
                mapping_index: object_plan.mapping_index,
                object,
                mapping,
                mapping_generation: prepared.layout_generation,
                security_scope,
                workspace: prepared.context.workspace,
                charge_owner,
                kind: object_plan.kind,
                share: object_plan.share,
                page_count: object_plan.page_count,
                base: object_plan.base,
                size: object_plan.size,
                source: object_plan.source,
            });
            self.object_count += 1;
            self.next_mapping_id += 1;
        }
        self.root_scopes[prepared.root_index as usize] = Some(security_scope);
        let receipt = BootRootObjectReceipt {
            generation: prepared.generation,
            root_index: prepared.root_index,
            role: prepared.role,
            security_scope,
            first_object_slot,
            object_count: prepared.mapping_count,
            object_set_digest: prepared.digest,
        };
        self.root_receipts[prepared.root_index as usize] = Some(receipt);
        self.next_root_index += 1;
        self.next_security_scope_id += 1;
        if self.next_root_index == self.blueprint.root_count {
            debug_assert_eq!(
                self.object_count,
                self.blueprint.requirements.memory_objects as usize
            );
            self.phase = BootMaterializerObjectPhase::ObjectsComplete;
        }
        Ok(receipt)
    }

    pub(crate) fn complete_object_registry(
        &self,
    ) -> Result<BootObjectRegistryReceipt, BootMaterializerError> {
        if self.phase != BootMaterializerObjectPhase::ObjectsComplete
            || self.object_count != self.blueprint.requirements.memory_objects as usize
        {
            return Err(BootMaterializerError::WrongPhase);
        }
        let registry_digest = object_registry_digest(
            self.generation,
            self.blueprint.bundle_digest,
            &self.objects,
            &self.root_receipts,
            self.object_count,
            self.blueprint.root_count,
            self.next_mapping_id,
            self.next_security_scope_id,
        );
        if digest_is_zero(&registry_digest) {
            return Err(BootMaterializerError::NamespaceExhausted);
        }
        Ok(BootObjectRegistryReceipt {
            generation: self.generation,
            bundle_digest: self.blueprint.bundle_digest,
            object_count: self.object_count as u32,
            root_count: self.blueprint.root_count,
            next_object_slot: self.object_count as u32,
            object_slot_generation_high_water: 1,
            next_mapping_id: self.next_mapping_id,
            next_security_scope_id: self.next_security_scope_id,
            registry_digest,
        })
    }

    /// Pre-handoff whole-generation rollback. Records are cleared in reverse allocation order;
    /// partial per-object retry is intentionally absent.
    pub(crate) fn abort_object_registry(
        &mut self,
    ) -> Result<BootObjectRollbackReceipt, BootMaterializerError> {
        if matches!(self.phase, BootMaterializerObjectPhase::Retired) {
            return Err(BootMaterializerError::WrongPhase);
        }
        let released_objects = self.object_count as u32;
        let mut released_digest = blake3::Hasher::new();
        released_digest.update(OBJECT_ROLLBACK_DIGEST_DOMAIN);
        released_digest.update(&self.generation.raw().to_le_bytes());
        released_digest.update(&self.blueprint.bundle_digest);
        while self.object_count != 0 {
            self.object_count -= 1;
            let record = self.objects[self.object_count]
                .take()
                .expect("allocated prefix cannot contain a hole");
            hash_record(&mut released_digest, record);
        }
        self.root_scopes = [None; MAX_BOOT_ROOTS];
        self.root_receipts = [None; MAX_BOOT_ROOTS];
        self.phase = BootMaterializerObjectPhase::Retired;
        let rollback_digest = *released_digest.finalize().as_bytes();
        Ok(BootObjectRollbackReceipt {
            generation: self.generation,
            bundle_digest: self.blueprint.bundle_digest,
            released_objects,
            rollback_digest,
        })
    }

    pub(crate) fn record(
        &self,
        root_index: u32,
        mapping_index: u32,
    ) -> Option<BootMemoryObjectRecord> {
        self.objects
            .iter()
            .flatten()
            .copied()
            .find(|record| record.root_index == root_index && record.mapping_index == mapping_index)
    }

    fn preflight_root_commit(
        &self,
        prepared: &PreparedBootRootObjects,
    ) -> Result<(), BootMaterializerError> {
        if self.phase != BootMaterializerObjectPhase::ObjectRegistryOpen {
            return Err(BootMaterializerError::WrongPhase);
        }
        let root = self
            .blueprint
            .root(prepared.root_index as usize)
            .ok_or(BootMaterializerError::WrongRoot)?;
        if prepared.generation != self.generation
            || prepared.bundle_digest != self.blueprint.bundle_digest
            || prepared.root_index != self.next_root_index
            || prepared.role != root.role
            || prepared.mapping_count != root.mapping_count
            || prepared.mapping_count == 0
            || self.root_receipts[prepared.root_index as usize].is_some()
            || self.root_scopes[prepared.root_index as usize].is_some()
            || prepared.digest
                != prepared_object_set_digest(
                    prepared.generation,
                    prepared.bundle_digest,
                    prepared.root_index,
                    prepared.role,
                    prepared.layout_generation,
                    prepared.context,
                    &prepared.objects,
                )
        {
            return Err(BootMaterializerError::WrongRoot);
        }
        for index in 0..prepared.mapping_count as usize {
            if prepared.objects[index].is_none() {
                return Err(BootMaterializerError::WrongRoot);
            }
        }
        if prepared.objects[prepared.mapping_count as usize..]
            .iter()
            .any(Option::is_some)
        {
            return Err(BootMaterializerError::WrongRoot);
        }
        let final_objects = self
            .object_count
            .checked_add(prepared.mapping_count as usize)
            .ok_or(BootMaterializerError::NamespaceExhausted)?;
        if final_objects > OBJECTS
            || final_objects > self.blueprint.requirements.memory_objects as usize
            || u32::try_from(final_objects).is_err()
        {
            return Err(BootMaterializerError::CapacityExceeded);
        }
        self.next_mapping_id
            .checked_add(prepared.mapping_count as u64)
            .ok_or(BootMaterializerError::NamespaceExhausted)?;
        self.next_security_scope_id
            .checked_add(1)
            .ok_or(BootMaterializerError::NamespaceExhausted)?;
        Ok(())
    }
}

fn validate_blueprint_capacity<const OBJECTS: usize>(
    generation: BootGenerationId,
    blueprint: BootGenerationBlueprint,
) -> Result<(), BootMaterializerError> {
    if generation.raw() == 0 || digest_is_zero(&blueprint.bundle_digest) {
        return Err(BootMaterializerError::InvalidGeneration);
    }
    if blueprint.root_count == 0
        || blueprint.root_count as usize > MAX_BOOT_ROOTS
        || blueprint.requirements.memory_objects != blueprint.requirements.mapping_records
        || blueprint.requirements.memory_objects as usize > OBJECTS
        || blueprint.pm_root_index >= blueprint.root_count
        || blueprint.mm_root_index >= blueprint.root_count
        || blueprint.pm_root_index == blueprint.mm_root_index
    {
        return Err(BootMaterializerError::CapacityExceeded);
    }
    let mut objects = 0u32;
    for root_index in 0..blueprint.root_count as usize {
        let root = blueprint
            .root(root_index)
            .ok_or(BootMaterializerError::WrongRoot)?;
        if root.root_index != root_index as u32 || root.mapping_count == 0 {
            return Err(BootMaterializerError::WrongRoot);
        }
        objects = objects
            .checked_add(root.mapping_count)
            .ok_or(BootMaterializerError::CapacityExceeded)?;
    }
    if objects != blueprint.requirements.memory_objects {
        return Err(BootMaterializerError::CapacityExceeded);
    }
    Ok(())
}

fn validate_context(
    generation: BootGenerationId,
    root: BootRootMaterializationSource<'_>,
    context: BoundExecutionContext,
) -> Result<(), BootMaterializerError> {
    if context.process.kind != HandleType::Process
        || context.process.generation == 0
        || context.workspace.raw() != root.execution_context.system_workspace_id
        || context.subject
            != (ExecutionSubject::BootRoot {
                generation,
                role: root.blueprint.role,
            })
    {
        return Err(BootMaterializerError::InvalidContext);
    }
    Ok(())
}

const fn object_policy(kind: RootImageMappingKind) -> (MappingObjectKind, PageShareMode) {
    match kind {
        RootImageMappingKind::SealedImage => (
            MappingObjectKind::SealedPackage,
            PageShareMode::ReadBorrowed,
        ),
        RootImageMappingKind::PrivateImage | RootImageMappingKind::ZeroedPrivate => {
            (MappingObjectKind::Anonymous, PageShareMode::Private)
        }
        RootImageMappingKind::Stack => (MappingObjectKind::Stack, PageShareMode::Private),
    }
}

fn prepared_object_set_digest(
    generation: BootGenerationId,
    bundle_digest: [u8; 32],
    root_index: u32,
    role: RootRoleId,
    layout_generation: u32,
    context: BoundExecutionContext,
    objects: &[Option<PreparedBootMemoryObject>; MAX_ROOT_IMAGE_MAPPINGS],
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(OBJECT_SET_DIGEST_DOMAIN);
    hasher.update(&generation.raw().to_le_bytes());
    hasher.update(&bundle_digest);
    hasher.update(&root_index.to_le_bytes());
    hasher.update(&role.raw().to_le_bytes());
    hasher.update(&layout_generation.to_le_bytes());
    hash_context(&mut hasher, context);
    for object in objects.iter().flatten() {
        hasher.update(&object.mapping_index.to_le_bytes());
        hasher.update(&[object.kind as u8, object.share as u8]);
        hasher.update(&object.page_count.to_le_bytes());
        hasher.update(&object.base.to_le_bytes());
        hasher.update(&object.size.to_le_bytes());
        hash_source(&mut hasher, object.source);
    }
    *hasher.finalize().as_bytes()
}

fn object_registry_digest<const OBJECTS: usize>(
    generation: BootGenerationId,
    bundle_digest: [u8; 32],
    objects: &[Option<BootMemoryObjectRecord>; OBJECTS],
    root_receipts: &[Option<BootRootObjectReceipt>; MAX_BOOT_ROOTS],
    object_count: usize,
    root_count: u32,
    next_mapping_id: u64,
    next_security_scope_id: u64,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(OBJECT_REGISTRY_DIGEST_DOMAIN);
    hasher.update(&generation.raw().to_le_bytes());
    hasher.update(&bundle_digest);
    hasher.update(&(object_count as u32).to_le_bytes());
    hasher.update(&root_count.to_le_bytes());
    hasher.update(&next_mapping_id.to_le_bytes());
    hasher.update(&next_security_scope_id.to_le_bytes());
    for record in objects.iter().take(object_count).flatten() {
        hash_record(&mut hasher, *record);
    }
    for receipt in root_receipts.iter().take(root_count as usize).flatten() {
        hasher.update(&receipt.root_index.to_le_bytes());
        hasher.update(&receipt.role.raw().to_le_bytes());
        hasher.update(&receipt.security_scope.raw().to_le_bytes());
        hasher.update(&receipt.first_object_slot.to_le_bytes());
        hasher.update(&receipt.object_count.to_le_bytes());
        hasher.update(&receipt.object_set_digest);
    }
    *hasher.finalize().as_bytes()
}

fn hash_record(hasher: &mut blake3::Hasher, record: BootMemoryObjectRecord) {
    hasher.update(&record.generation.raw().to_le_bytes());
    hasher.update(&record.root_index.to_le_bytes());
    hasher.update(&record.role.raw().to_le_bytes());
    hasher.update(&record.mapping_index.to_le_bytes());
    hasher.update(&record.object.slot.to_le_bytes());
    hasher.update(&record.object.generation.to_le_bytes());
    hasher.update(&record.mapping.raw().to_le_bytes());
    hasher.update(&record.mapping_generation.to_le_bytes());
    hasher.update(&record.security_scope.raw().to_le_bytes());
    hasher.update(&record.workspace.raw().to_le_bytes());
    hash_charge_owner(hasher, record.charge_owner);
    hasher.update(&[record.kind as u8, record.share as u8]);
    hasher.update(&record.page_count.to_le_bytes());
    hasher.update(&record.base.to_le_bytes());
    hasher.update(&record.size.to_le_bytes());
    hash_source(hasher, record.source);
}

fn hash_context(hasher: &mut blake3::Hasher, context: BoundExecutionContext) {
    hash_subject(hasher, context.subject);
    hasher.update(&context.workspace.raw().to_le_bytes());
    hasher.update(&context.package_instance.raw().to_le_bytes());
    hash_object_ref(hasher, context.process);
}

fn hash_charge_owner(hasher: &mut blake3::Hasher, owner: ChargeOwner) {
    hash_subject(hasher, owner.subject);
    hasher.update(&owner.workspace.raw().to_le_bytes());
    hasher.update(&owner.package_instance.raw().to_le_bytes());
}

fn hash_subject(hasher: &mut blake3::Hasher, subject: ExecutionSubject) {
    match subject {
        ExecutionSubject::User(user) => {
            hasher.update(&[0]);
            hasher.update(&user.raw().to_le_bytes());
        }
        ExecutionSubject::BootRoot { generation, role } => {
            hasher.update(&[1]);
            hasher.update(&generation.raw().to_le_bytes());
            hasher.update(&role.raw().to_le_bytes());
        }
    }
}

fn hash_object_ref(hasher: &mut blake3::Hasher, object: ObjectRef) {
    hasher.update(&(object.kind as u16).to_le_bytes());
    hasher.update(&object.slot.to_le_bytes());
    hasher.update(&object.generation.to_le_bytes());
}

fn hash_source(hasher: &mut blake3::Hasher, source: BootMemoryObjectSource) {
    match source {
        BootMemoryObjectSource::RootImageSlice {
            root_image_digest,
            source_offset,
            source_bytes,
        } => {
            hasher.update(&[0]);
            hasher.update(&root_image_digest);
            hasher.update(&source_offset.to_le_bytes());
            hasher.update(&source_bytes.to_le_bytes());
        }
        BootMemoryObjectSource::ZeroFill => {
            hasher.update(&[1]);
        }
    }
}

fn digest_is_zero(digest: &[u8; 32]) -> bool {
    digest.iter().fold(0u8, |acc, byte| acc | *byte) == 0
}
