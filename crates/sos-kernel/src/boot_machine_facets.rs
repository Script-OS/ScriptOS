//! Generation-local machine facet views installed into BootServiceSet roots.
//!
//! These objects are neither Endpoint aliases nor the underlying HiveBase/clock authorities.
//! Machine policy first approves an exact signed InitialHandle intent; this authority then binds
//! that proof to the actual root Process, lifecycle epoch, BootGeneration, source lease and
//! ClockEpoch. Each object owns exactly one initial-table reference: generic retain, Duplicate,
//! Delegate and Borrow therefore fail closed. Prepublication rollback releases the exact object
//! and advances its handle generation before the materializer may return any lifecycle draft.

use security::RevocationStamp;
use shared::{
    boot_bundle::MAX_BOOT_ROOTS,
    boot_root::MAX_INITIAL_HANDLE_ENTRIES,
    kernel_abi::{
        HandleType, KernelStatus, RawHandle, BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
        BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION, BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
    },
};

use crate::{
    boot_generation::BootMachineFacetPolicyProfile,
    capability::{HandleTableSnapshotId, ObjectAccess, ObjectRef},
    lifecycle::{
        BootGenerationId, ExecutionSubject, LifecycleEpoch, PermitIssuer, RootRoleId, StartFact,
    },
    objects::BootMonotonicClockAccess,
};

const MAX_BOOT_MACHINE_FACETS: usize = MAX_BOOT_ROOTS * MAX_INITIAL_HANDLE_ENTRIES;
const GATEWAY_REVOCATION_AUTHORITY: u64 = 0x534f_5348_4247_4154;
const CLOCK_REVOCATION_AUTHORITY: u64 = 0x534f_5342_4d43_4c4b;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootMachineFacetBinding {
    pub generation: BootGenerationId,
    pub bundle_digest: [u8; 32],
    pub boot_attempt: u64,
    pub physical_slot_generation: u64,
    pub trust_policy_epoch: u64,
    pub source_lease_epoch: u64,
    pub root_index: u32,
    pub root_role: RootRoleId,
    pub process: ObjectRef,
    pub prepared_lifecycle_epoch: LifecycleEpoch,
    pub initial_handle_plan_digest: [u8; 32],
    pub handle_index: u32,
    pub interface_id: [u64; 2],
    pub interface_revision: u32,
    pub clock_epoch: u32,
    pub timebase_frequency: u64,
}

impl BootMachineFacetBinding {
    fn is_well_formed(self) -> bool {
        self.process.kind == HandleType::Process
            && self.process.generation != 0
            && !digest_is_zero(&self.bundle_digest)
            && self.boot_attempt != 0
            && self.physical_slot_generation != 0
            && self.trust_policy_epoch != 0
            && self.source_lease_epoch != 0
            && self.root_index < MAX_BOOT_ROOTS as u32
            && !digest_is_zero(&self.initial_handle_plan_digest)
            && self.handle_index < MAX_INITIAL_HANDLE_ENTRIES as u32
            && self.interface_id != [0, 0]
            && self.interface_revision != 0
            && self.clock_epoch != 0
            && self.timebase_frequency != 0
    }
}

/// Canonical ordinary target and checked initial plan, derived only from its original permit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryClockBinding {
    pub generation: BootGenerationId,
    pub timebase_frequency: u64,
    pub permit: ObjectRef,
    pub process: ObjectRef,
    pub lifecycle_epoch: LifecycleEpoch,
    pub launch: crate::lifecycle::LaunchOperationId,
    pub context: crate::lifecycle::ExecutionContext,
    pub plan: shared::namespace::CoreInitialPlan,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BootMachineFacetKind {
    HiveBaseGateway { resource_key: u64 },
    BootMonotonicClock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BootMachineFacetSlot {
    Vacant {
        next_generation: u32,
    },
    Prepared {
        object_generation: u32,
        binding: BootMachineFacetBinding,
        profile: BootMachineFacetPolicyProfile,
        kind: BootMachineFacetKind,
    },
    Active {
        object_generation: u32,
        binding: BootMachineFacetBinding,
        profile: BootMachineFacetPolicyProfile,
        kind: BootMachineFacetKind,
        initial_handle_table: HandleTableSnapshotId,
        start_commit_sequence: u64,
    },
    PreparedOrdinaryClock { object_generation: u32, binding: OrdinaryClockBinding },
    ActiveOrdinaryClock { object_generation: u32, binding: OrdinaryClockBinding,
        start_commit_sequence: u64 },
    Retired,
}

/// One root-bound machine view prepared for activation at the provider's exact StartCommit.
#[must_use = "machine facet activation must commit before the root becomes schedulable"]
pub(crate) struct PreparedBootMachineFacetActivation {
    object: ObjectRef,
    binding: BootMachineFacetBinding,
    profile: BootMachineFacetPolicyProfile,
    kind: BootMachineFacetKind,
    initial_handle_table: HandleTableSnapshotId,
}

/// The sole kernel-private mint/revoke authority for boot machine facet views.
pub(crate) struct BootMachineFacetAuthority {
    slots: [BootMachineFacetSlot; MAX_BOOT_MACHINE_FACETS],
}

impl BootMachineFacetAuthority {
    pub(crate) const fn new() -> Self {
        Self {
            slots: [BootMachineFacetSlot::Vacant { next_generation: 1 }; MAX_BOOT_MACHINE_FACETS],
        }
    }

    pub(crate) fn init_in_place(out: &mut core::mem::MaybeUninit<Self>) {
        let ptr = out.as_mut_ptr();
        // SAFETY: the boot owner supplies unpublished final storage. Write one vacant slot
        // at a time so the complete facet arena is never materialized on the bootstrap stack.
        unsafe {
            let slots = core::ptr::addr_of_mut!((*ptr).slots).cast::<BootMachineFacetSlot>();
            for index in 0..MAX_BOOT_MACHINE_FACETS {
                slots
                    .add(index)
                    .write(BootMachineFacetSlot::Vacant { next_generation: 1 });
            }
        }
    }

    pub(crate) fn mint_gateway(
        &mut self,
        binding: BootMachineFacetBinding,
        resource_key: u64,
        profile: BootMachineFacetPolicyProfile,
    ) -> Result<ObjectRef, KernelStatus> {
        if resource_key == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        self.mint(
            HandleType::HiveBaseGateway,
            binding,
            profile,
            BootMachineFacetKind::HiveBaseGateway { resource_key },
        )
    }

    pub(crate) fn mint_clock(
        &mut self,
        binding: BootMachineFacetBinding,
        profile: BootMachineFacetPolicyProfile,
    ) -> Result<ObjectRef, KernelStatus> {
        if binding.interface_id != BOOT_MONOTONIC_CLOCK_INTERFACE_ID
            || binding.interface_revision != BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION
            || profile.operation_set_id != BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        self.mint(
            HandleType::Clock,
            binding,
            profile,
            BootMachineFacetKind::BootMonotonicClock,
        )
    }

    fn mint(
        &mut self,
        object_type: HandleType,
        binding: BootMachineFacetBinding,
        profile: BootMachineFacetPolicyProfile,
        kind: BootMachineFacetKind,
    ) -> Result<ObjectRef, KernelStatus> {
        if !binding.is_well_formed() || !profile.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let slot_index = self
            .slots
            .iter()
            .position(|slot| matches!(slot, BootMachineFacetSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let object_generation = match self.slots[slot_index] {
            BootMachineFacetSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!("selected machine facet slot must be vacant"),
        };
        let object = ObjectRef::new(object_type, slot_index as u32, object_generation)
            .ok_or(KernelStatus::ResourceExhausted)?;
        self.slots[slot_index] = BootMachineFacetSlot::Prepared {
            object_generation,
            binding,
            profile,
            kind,
        };
        Ok(object)
    }

    pub(crate) fn mint_ordinary_clock(&mut self, binding: OrdinaryClockBinding)
        -> Result<ObjectRef, KernelStatus> {
        if binding.permit.kind != HandleType::StartPermit || binding.process.kind != HandleType::Process
            || binding.plan.kernel_clock().is_none()
            || binding.timebase_frequency == 0
            || !matches!(binding.context.subject, ExecutionSubject::System { .. } | ExecutionSubject::User(_))
        { return Err(KernelStatus::InvalidDescriptor); }
        let slot = self.slots.iter().position(|slot| matches!(slot, BootMachineFacetSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let BootMachineFacetSlot::Vacant { next_generation } = self.slots[slot] else { unreachable!() };
        let object = ObjectRef::new(HandleType::Clock, slot as u32, next_generation)
            .ok_or(KernelStatus::ResourceExhausted)?;
        self.slots[slot] = BootMachineFacetSlot::PreparedOrdinaryClock {
            object_generation: next_generation, binding };
        Ok(object)
    }

    pub(crate) fn preflight_ordinary_clock_activation(&self, object: ObjectRef,
        binding: OrdinaryClockBinding) -> Result<(), KernelStatus> {
        match self.slots.get(object.slot as usize) {
            Some(BootMachineFacetSlot::PreparedOrdinaryClock { object_generation, binding: current })
                if object.kind == HandleType::Clock && object.generation == *object_generation
                    && binding == *current => Ok(()),
            _ => Err(KernelStatus::StalePermit),
        }
    }

    pub(crate) fn commit_ordinary_clock_activation(&mut self, object: ObjectRef,
        binding: OrdinaryClockBinding, fact: StartFact) {
        self.preflight_ordinary_clock_activation(object, binding)
            .expect("same-gate ordinary Clock activation");
        assert_eq!(fact.process, binding.process);
        assert_eq!(fact.lifecycle_epoch, binding.lifecycle_epoch);
        assert_eq!(fact.launch, binding.launch);
        assert_eq!(fact.context.subject, binding.context.subject);
        assert_eq!(fact.context.workspace, binding.context.workspace);
        assert_eq!(fact.context.package_instance, binding.context.package_instance);
        assert!(matches!(fact.issuer, PermitIssuer::Assembler { .. }));
        assert_ne!(fact.start_commit_sequence, 0);
        self.slots[object.slot as usize] = BootMachineFacetSlot::ActiveOrdinaryClock {
            object_generation: object.generation, binding, start_commit_sequence: fact.start_commit_sequence };
    }

    fn current_revocation_for(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        let slot = self
            .slots
            .get(object.slot as usize)
            .ok_or(KernelStatus::StaleHandle)?;
        let (object_generation, expected_type) = match *slot {
            BootMachineFacetSlot::PreparedOrdinaryClock { object_generation, .. }
            | BootMachineFacetSlot::ActiveOrdinaryClock { object_generation, .. } => (object_generation, HandleType::Clock),
            BootMachineFacetSlot::Prepared {
                object_generation,
                kind: BootMachineFacetKind::HiveBaseGateway { .. },
                ..
            } => (object_generation, HandleType::HiveBaseGateway),
            BootMachineFacetSlot::Prepared {
                object_generation,
                kind: BootMachineFacetKind::BootMonotonicClock,
                ..
            } => (object_generation, HandleType::Clock),
            BootMachineFacetSlot::Active {
                object_generation,
                kind: BootMachineFacetKind::HiveBaseGateway { .. },
                ..
            } => (object_generation, HandleType::HiveBaseGateway),
            BootMachineFacetSlot::Active {
                object_generation,
                kind: BootMachineFacetKind::BootMonotonicClock,
                ..
            } => (object_generation, HandleType::Clock),
            BootMachineFacetSlot::Vacant { .. } | BootMachineFacetSlot::Retired => {
                return Err(KernelStatus::StaleHandle)
            }
        };
        if object.kind != expected_type {
            return Err(KernelStatus::WrongHandleType);
        }
        if object.generation != object_generation {
            return Err(KernelStatus::StaleHandle);
        }
        Ok(RevocationStamp::new(
            match expected_type {
                HandleType::HiveBaseGateway => GATEWAY_REVOCATION_AUTHORITY,
                HandleType::Clock => CLOCK_REVOCATION_AUTHORITY,
                _ => unreachable!("machine facets use only their two ABI object types"),
            },
            u64::from(object_generation),
        ))
    }

    pub(crate) fn preflight_unpublished_return(
        &self,
        object: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let slot = self
            .slots
            .get(object.slot as usize)
            .ok_or(KernelStatus::StaleHandle)?;
        let (object_generation, expected_type) = match *slot {
            BootMachineFacetSlot::Prepared {
                object_generation,
                kind: BootMachineFacetKind::HiveBaseGateway { .. },
                ..
            } => (object_generation, HandleType::HiveBaseGateway),
            BootMachineFacetSlot::Prepared {
                object_generation,
                kind: BootMachineFacetKind::BootMonotonicClock,
                ..
            } => (object_generation, HandleType::Clock),
            BootMachineFacetSlot::PreparedOrdinaryClock { object_generation, .. } => (object_generation, HandleType::Clock),
            BootMachineFacetSlot::ActiveOrdinaryClock { .. }
            | BootMachineFacetSlot::Active { .. }
            | BootMachineFacetSlot::Vacant { .. }
            | BootMachineFacetSlot::Retired => return Err(KernelStatus::WrongState),
        };
        if object.kind != expected_type {
            return Err(KernelStatus::WrongHandleType);
        }
        if object.generation != object_generation {
            return Err(KernelStatus::StaleHandle);
        }
        Ok(())
    }

    /// Root StartCommit 的 effect-free activation half. The table identity is the exact
    /// BootStaged snapshot already bound into the root materialization receipt; it is never
    /// reconstructed from a post-publication RawHandle table.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn preflight_activate(
        &self,
        object: ObjectRef,
        generation: BootGenerationId,
        role: RootRoleId,
        process: ObjectRef,
        lifecycle_epoch: LifecycleEpoch,
        initial_handle_table: HandleTableSnapshotId,
    ) -> Result<PreparedBootMachineFacetActivation, KernelStatus> {
        if initial_handle_table.bytes() == [0; 32] {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let (object_generation, binding, profile, kind) = match self
            .slots
            .get(object.slot as usize)
            .copied()
            .ok_or(KernelStatus::StaleHandle)?
        {
            BootMachineFacetSlot::Prepared {
                object_generation,
                binding,
                profile,
                kind,
            } => (object_generation, binding, profile, kind),
            BootMachineFacetSlot::Active { .. } => return Err(KernelStatus::AlreadyCompleted),
            BootMachineFacetSlot::Vacant { .. } | BootMachineFacetSlot::Retired
            | BootMachineFacetSlot::PreparedOrdinaryClock { .. } | BootMachineFacetSlot::ActiveOrdinaryClock { .. } => {
                return Err(KernelStatus::StaleHandle)
            }
        };
        let expected_type = match kind {
            BootMachineFacetKind::HiveBaseGateway { .. } => HandleType::HiveBaseGateway,
            BootMachineFacetKind::BootMonotonicClock => HandleType::Clock,
        };
        if object.kind != expected_type
            || object.generation != object_generation
            || binding.generation != generation
            || binding.root_role != role
            || binding.process != process
            || binding.prepared_lifecycle_epoch != lifecycle_epoch
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(PreparedBootMachineFacetActivation {
            object,
            binding,
            profile,
            kind,
            initial_handle_table,
        })
    }

    /// Derive the complete Prepared machine-facet set for one boot provider from the facet
    /// authority itself. The StartCommit composite must compare this set with the exact
    /// BootStaged table snapshot so neither an unstaged orphan nor an unactivated staged view can
    /// survive materializer retirement.
    pub(crate) fn prepared_root_objects(
        &self,
        generation: BootGenerationId,
        role: RootRoleId,
        process: ObjectRef,
        lifecycle_epoch: LifecycleEpoch,
    ) -> Result<([Option<ObjectRef>; MAX_BOOT_MACHINE_FACETS], usize), KernelStatus> {
        let mut objects = [None; MAX_BOOT_MACHINE_FACETS];
        let count = self.prepared_root_objects_into(
            generation,
            role,
            process,
            lifecycle_epoch,
            &mut objects,
        )?;
        Ok((objects, count))
    }

    /// Write this root's prepared machine-facet objects into caller storage. A single root's
    /// initial table is bounded by `MAX_INITIAL_HANDLE_ENTRIES`; the arena itself is larger.
    #[inline(never)]
    pub(crate) fn prepared_root_objects_into(
        &self,
        generation: BootGenerationId,
        role: RootRoleId,
        process: ObjectRef,
        lifecycle_epoch: LifecycleEpoch,
        objects: &mut [Option<ObjectRef>],
    ) -> Result<usize, KernelStatus> {
        let mut count = 0usize;
        for (slot, state) in self.slots.iter().copied().enumerate() {
            let (object_generation, binding, kind) = match state {
                BootMachineFacetSlot::Prepared {
                    object_generation,
                    binding,
                    kind,
                    ..
                } => (object_generation, binding, kind),
                BootMachineFacetSlot::Active { binding, .. } if binding.process == process => {
                    return Err(KernelStatus::AlreadyCompleted)
                }
                BootMachineFacetSlot::Vacant { .. }
                | BootMachineFacetSlot::Retired
                | BootMachineFacetSlot::PreparedOrdinaryClock { .. }
                | BootMachineFacetSlot::ActiveOrdinaryClock { .. }
                | BootMachineFacetSlot::Active { .. } => continue,
            };
            if binding.process != process {
                continue;
            }
            if binding.generation != generation
                || binding.root_role != role
                || binding.prepared_lifecycle_epoch != lifecycle_epoch
            {
                return Err(KernelStatus::StalePermit);
            }
            let kind = match kind {
                BootMachineFacetKind::HiveBaseGateway { .. } => HandleType::HiveBaseGateway,
                BootMachineFacetKind::BootMonotonicClock => HandleType::Clock,
            };
            let Some(slot_ref) = objects.get_mut(count) else {
                return Err(KernelStatus::ResourceExhausted);
            };
            *slot_ref = ObjectRef::new(kind, slot as u32, object_generation);
            if slot_ref.is_none() {
                return Err(KernelStatus::StalePermit);
            }
            count += 1;
        }
        Ok(count)
    }

    /// [`Self::preflight_activate`] 后的不可失败 half. The actual StartFact supplies the
    /// previously unknowable monotonic start sequence and is checked against the sealed binding.
    pub(crate) fn commit_activate(
        &mut self,
        plan: PreparedBootMachineFacetActivation,
        fact: StartFact,
    ) {
        let object_generation = match self.slots[plan.object.slot as usize] {
            BootMachineFacetSlot::Prepared {
                object_generation,
                binding,
                profile,
                kind,
            } if object_generation == plan.object.generation
                && binding == plan.binding
                && profile == plan.profile
                && kind == plan.kind =>
            {
                object_generation
            }
            _ => unreachable!("machine facet activation preflight fixed exact slot"),
        };
        assert_eq!(fact.process, plan.binding.process);
        assert_eq!(fact.context.process, plan.binding.process);
        assert_eq!(fact.lifecycle_epoch, plan.binding.prepared_lifecycle_epoch);
        assert_eq!(
            fact.context.subject,
            ExecutionSubject::BootRoot {
                generation: plan.binding.generation,
                role: plan.binding.root_role,
            }
        );
        assert_eq!(
            fact.issuer,
            PermitIssuer::BootServiceSet {
                generation: plan.binding.generation,
            }
        );
        assert_ne!(fact.start_commit_sequence, 0);
        self.slots[plan.object.slot as usize] = BootMachineFacetSlot::Active {
            object_generation,
            binding: plan.binding,
            profile: plan.profile,
            kind: plan.kind,
            initial_handle_table: plan.initial_handle_table,
            start_commit_sequence: fact.start_commit_sequence,
        };
    }

    fn release_exact(&mut self, object: ObjectRef) {
        let Some(slot) = self.slots.get_mut(object.slot as usize) else {
            return;
        };
        let (object_generation, expected_type) = match *slot {
            BootMachineFacetSlot::PreparedOrdinaryClock { object_generation, .. }
            | BootMachineFacetSlot::ActiveOrdinaryClock { object_generation, .. } => (object_generation, HandleType::Clock),
            BootMachineFacetSlot::Prepared {
                object_generation,
                kind: BootMachineFacetKind::HiveBaseGateway { .. },
                ..
            } => (object_generation, HandleType::HiveBaseGateway),
            BootMachineFacetSlot::Prepared {
                object_generation,
                kind: BootMachineFacetKind::BootMonotonicClock,
                ..
            } => (object_generation, HandleType::Clock),
            BootMachineFacetSlot::Active {
                object_generation,
                kind: BootMachineFacetKind::HiveBaseGateway { .. },
                ..
            } => (object_generation, HandleType::HiveBaseGateway),
            BootMachineFacetSlot::Active {
                object_generation,
                kind: BootMachineFacetKind::BootMonotonicClock,
                ..
            } => (object_generation, HandleType::Clock),
            BootMachineFacetSlot::Vacant { .. } | BootMachineFacetSlot::Retired => return,
        };
        if object.kind != expected_type || object.generation != object_generation {
            return;
        }
        *slot = if object_generation == RawHandle::GENERATION_MASK as u32 {
            BootMachineFacetSlot::Retired
        } else {
            BootMachineFacetSlot::Vacant {
                next_generation: object_generation + 1,
            }
        };
    }

    #[cfg(test)]
    fn binding(&self, object: ObjectRef) -> Option<BootMachineFacetBinding> {
        match self.slots.get(object.slot as usize)? {
            BootMachineFacetSlot::Prepared {
                object_generation,
                binding,
                ..
            }
            | BootMachineFacetSlot::Active {
                object_generation,
                binding,
                ..
            } if object.generation == *object_generation => Some(*binding),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn active_start_sequence(&self, object: ObjectRef) -> Option<u64> {
        match self.slots.get(object.slot as usize)? {
            BootMachineFacetSlot::Active {
                object_generation,
                start_commit_sequence,
                ..
            } if object.generation == *object_generation => Some(*start_commit_sequence),
            _ => None,
        }
    }
}

impl Default for BootMachineFacetAuthority {
    fn default() -> Self {
        Self::new()
    }
}

impl ObjectAccess for BootMachineFacetAuthority {
    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        self.current_revocation_for(object)
    }

    fn buffer_len(&self, _object: ObjectRef) -> Result<usize, KernelStatus> {
        Err(KernelStatus::WrongHandleType)
    }

    fn read_buffer_exact(
        &self,
        _object: ObjectRef,
        _output: &mut [u8],
    ) -> Result<(), KernelStatus> {
        Err(KernelStatus::WrongHandleType)
    }

    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        self.current_revocation_for(object)?;
        Err(KernelStatus::OperationDenied)
    }

    fn release(&mut self, object: ObjectRef) {
        self.release_exact(object);
    }
}

impl BootMonotonicClockAccess for BootMachineFacetAuthority {
    fn read_boot_monotonic_snapshot(
        &self,
        object: ObjectRef,
        caller: ObjectRef,
        caller_lifecycle_epoch: LifecycleEpoch,
        snapshot: security::Deadline,
    ) -> Result<(security::Deadline, u64), KernelStatus> {
        let slot = self
            .slots
            .get(object.slot as usize)
            .ok_or(KernelStatus::StaleHandle)?;
        match *slot {
            BootMachineFacetSlot::ActiveOrdinaryClock { object_generation, binding, .. } => {
                if object.kind != HandleType::Clock || object.generation != object_generation {
                    return Err(KernelStatus::StaleHandle);
                }
                if binding.process != caller || binding.lifecycle_epoch != caller_lifecycle_epoch {
                    return Err(KernelStatus::OperationDenied);
                }
                if binding.plan.deadline().clock_epoch != snapshot.clock_epoch {
                    return Err(KernelStatus::ClockEpochMismatch);
                }
                return Ok((snapshot, binding.timebase_frequency));
            }
            BootMachineFacetSlot::PreparedOrdinaryClock { .. } => return Err(KernelStatus::ProviderDead),
            _ => {},
        }
        let (object_generation, binding, profile) = match *slot {
            BootMachineFacetSlot::Active {
                object_generation,
                binding,
                profile,
                kind: BootMachineFacetKind::BootMonotonicClock,
                ..
            } => (object_generation, binding, profile),
            BootMachineFacetSlot::Prepared {
                kind: BootMachineFacetKind::BootMonotonicClock,
                ..
            } => return Err(KernelStatus::ProviderDead),
            BootMachineFacetSlot::Prepared { .. } | BootMachineFacetSlot::Active { .. } => {
                return Err(KernelStatus::WrongHandleType)
            }
            BootMachineFacetSlot::Vacant { .. } | BootMachineFacetSlot::Retired
            | BootMachineFacetSlot::PreparedOrdinaryClock { .. } | BootMachineFacetSlot::ActiveOrdinaryClock { .. } => {
                return Err(KernelStatus::StaleHandle)
            }
        };
        if object.kind != HandleType::Clock {
            return Err(KernelStatus::WrongHandleType);
        }
        if object.generation != object_generation {
            return Err(KernelStatus::StaleHandle);
        }
        if binding.process != caller
            || binding.prepared_lifecycle_epoch != caller_lifecycle_epoch
            || binding.interface_id != BOOT_MONOTONIC_CLOCK_INTERFACE_ID
            || binding.interface_revision != BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION
            || profile.operation_set_id != BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID
        {
            return Err(KernelStatus::OperationDenied);
        }
        if binding.clock_epoch != snapshot.clock_epoch {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        Ok((snapshot, binding.timebase_frequency))
    }
}

fn digest_is_zero(digest: &[u8; 32]) -> bool {
    digest.iter().all(|byte| *byte == 0)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::lifecycle::{
        AddressSpaceId, BoundExecutionContext, InitialGrantDigest, LaunchOperationId,
        LifecycleEpoch, PackageInstanceId, WorkspaceId,
    };
    use shared::kernel_abi::KERNEL_ABI_REVISION;

    pub(crate) fn binding() -> BootMachineFacetBinding {
        BootMachineFacetBinding {
            generation: BootGenerationId::new(1).unwrap(),
            bundle_digest: [1; 32],
            boot_attempt: 2,
            physical_slot_generation: 3,
            trust_policy_epoch: 4,
            source_lease_epoch: 5,
            root_index: 0,
            root_role: RootRoleId::new(6).unwrap(),
            process: ObjectRef::new(HandleType::Process, 7, 1).unwrap(),
            prepared_lifecycle_epoch: LifecycleEpoch::new(8).unwrap(),
            initial_handle_plan_digest: [9; 32],
            handle_index: 1,
            interface_id: BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
            interface_revision: BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
            clock_epoch: 13,
            timebase_frequency: 1_000_003,
        }
    }

    const PROFILE: BootMachineFacetPolicyProfile = BootMachineFacetPolicyProfile {
        operation_set_id: BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
        facet_policy_id: 15,
    };

    pub(crate) fn start_fact(binding: BootMachineFacetBinding, sequence: u64) -> StartFact {
        StartFact {
            process: binding.process,
            thread: ObjectRef::new(HandleType::Thread, 9, 1).unwrap(),
            launch: LaunchOperationId::new(10).unwrap(),
            lifecycle_epoch: binding.prepared_lifecycle_epoch,
            initial_grant_digest: InitialGrantDigest::from_bytes([0x31; 32]),
            initial_layout_seal_digest: [0x41; 32],
            address_space: AddressSpaceId::new(11, 1).unwrap(),
            issuer: PermitIssuer::BootServiceSet {
                generation: binding.generation,
            },
            context: BoundExecutionContext {
                subject: ExecutionSubject::BootRoot {
                    generation: binding.generation,
                    role: binding.root_role,
                },
                workspace: crate::lifecycle::WorkspaceGeneration {
                    workspace: WorkspaceId::new(12).unwrap(),
                    generation: 1,
                },
                package_instance: PackageInstanceId::new(13).unwrap(),
                process: binding.process,
            },
            abi_revision: KERNEL_ABI_REVISION,
            start_commit_sequence: sequence,
        }
    }

    #[test]
    fn gateway_and_clock_are_distinct_exact_nonretainable_views() {
        let mut authority = BootMachineFacetAuthority::new();
        let gateway = authority.mint_gateway(binding(), 14, PROFILE).unwrap();
        let mut clock_binding = binding();
        clock_binding.handle_index = 2;
        let clock = authority.mint_clock(clock_binding, PROFILE).unwrap();

        assert_eq!(gateway.kind, HandleType::HiveBaseGateway);
        assert_eq!(clock.kind, HandleType::Clock);
        assert_ne!(
            authority.current_revocation(gateway).unwrap().authority,
            authority.current_revocation(clock).unwrap().authority
        );
        assert_eq!(authority.binding(gateway), Some(binding()));
        assert_eq!(authority.binding(clock), Some(clock_binding));
        assert_eq!(
            authority.retain(gateway),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(authority.retain(clock), Err(KernelStatus::OperationDenied));

        authority.release(gateway);
        authority.release(clock);
        assert_eq!(
            authority.current_revocation(gateway),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            authority.current_revocation(clock),
            Err(KernelStatus::StaleHandle)
        );
        let next = authority.mint_gateway(binding(), 14, PROFILE).unwrap();
        assert_eq!(next.slot, gateway.slot);
        assert_eq!(next.generation, gateway.generation + 1);
    }

    #[test]
    fn malformed_machine_binding_fails_before_slot_mutation() {
        let mut authority = BootMachineFacetAuthority::new();
        let mut malformed = binding();
        malformed.clock_epoch = 0;
        assert_eq!(
            authority.mint_clock(malformed, PROFILE),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            authority.mint_gateway(binding(), 0, PROFILE),
            Err(KernelStatus::InvalidDescriptor)
        );
        let object = authority.mint_clock(binding(), PROFILE).unwrap();
        assert_eq!(object.slot, 0);
        assert_eq!(object.generation, 1);
    }

    #[test]
    fn clock_contract_is_exact_and_reads_only_active_owner_snapshot() {
        let mut authority = BootMachineFacetAuthority::new();
        let exact = binding();

        let mut wrong_interface = exact;
        wrong_interface.interface_id[1] ^= 1;
        assert_eq!(
            authority.mint_clock(wrong_interface, PROFILE),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut wrong_revision = exact;
        wrong_revision.interface_revision += 1;
        assert_eq!(
            authority.mint_clock(wrong_revision, PROFILE),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut wrong_profile = PROFILE;
        wrong_profile.operation_set_id ^= 1;
        assert_eq!(
            authority.mint_clock(exact, wrong_profile),
            Err(KernelStatus::InvalidDescriptor)
        );

        let clock = authority.mint_clock(exact, PROFILE).unwrap();
        let snapshot = security::Deadline::new(99, exact.clock_epoch);
        assert_eq!(
            authority.read_boot_monotonic_snapshot(
                clock,
                exact.process,
                exact.prepared_lifecycle_epoch,
                snapshot,
            ),
            Err(KernelStatus::ProviderDead)
        );
        let table = crate::capability::HandleTable::<1>::new().snapshot_id();
        let activation = authority
            .preflight_activate(
                clock,
                exact.generation,
                exact.root_role,
                exact.process,
                exact.prepared_lifecycle_epoch,
                table,
            )
            .unwrap();
        authority.commit_activate(activation, start_fact(exact, 1));
        assert_eq!(
            authority.preflight_unpublished_return(clock),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(
            authority.read_boot_monotonic_snapshot(
                clock,
                exact.process,
                exact.prepared_lifecycle_epoch,
                snapshot,
            ),
            Ok((snapshot, exact.timebase_frequency))
        );
        let stranger = ObjectRef::new(HandleType::Process, exact.process.slot + 1, 1).unwrap();
        assert_eq!(
            authority.read_boot_monotonic_snapshot(
                clock,
                stranger,
                exact.prepared_lifecycle_epoch,
                snapshot,
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.read_boot_monotonic_snapshot(
                clock,
                exact.process,
                LifecycleEpoch::new(exact.prepared_lifecycle_epoch.raw() + 1).unwrap(),
                snapshot,
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.read_boot_monotonic_snapshot(
                clock,
                exact.process,
                exact.prepared_lifecycle_epoch,
                security::Deadline::new(99, exact.clock_epoch + 1),
            ),
            Err(KernelStatus::ClockEpochMismatch)
        );
    }
}
