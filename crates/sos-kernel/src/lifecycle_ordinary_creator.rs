//! Ordinary launch resource custody in the original AddressSpace arena. This internal
//! mechanism does not authenticate an IPC request or introduce a Native creation operation.
//! The runtime composite must authenticate the current MM capability and the assembler's
//! sealed request before entry; the owners below independently recheck their retained facts.

use super::*;
use crate::memory_control::{ActiveMemoryControlFact, MemoryControlAuthority};

/// Resource creator and business caller are different incarnations. Neither is a target
/// Process: a sealed-unbound target has no Process or ExitOperation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryCreatorIdentity {
    memory_control: ObjectRef,
    control_epoch: u64,
    mm: ObjectRef,
    mm_epoch: LifecycleEpoch,
    assembler: ObjectRef,
    assembler_epoch: LifecycleEpoch,
    authority: ObjectRef,
    authority_epoch: u32,
    launch: LaunchOperationId,
    assembly: AssemblyRevision,
    target: ExecutionContext,
}

impl OrdinaryCreatorIdentity {
    pub(crate) fn digest(self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        self.hash_into(&mut hasher);
        *hasher.finalize().as_bytes()
    }

    fn hash_into(self, hasher: &mut blake3::Hasher) {
        hasher.update(b"ScriptOS Ordinary Launch Creator v1\0");
        for object in [self.memory_control, self.mm, self.assembler, self.authority] {
            hasher.update(&(object.kind as u16).to_le_bytes());
            hasher.update(&object.slot.to_le_bytes());
            hasher.update(&object.generation.to_le_bytes());
        }
        hasher.update(&self.control_epoch.to_le_bytes());
        hasher.update(&self.mm_epoch.raw().to_le_bytes());
        hasher.update(&self.assembler_epoch.raw().to_le_bytes());
        hasher.update(&self.authority_epoch.to_le_bytes());
        hasher.update(&self.launch.raw().to_le_bytes());
        hasher.update(&self.assembly.raw().to_le_bytes());
        hasher.update(&self.target.workspace.workspace.raw().to_le_bytes());
        hasher.update(&self.target.workspace.generation.to_le_bytes());
        // This first ordinary SYSTEM slice binds the exact target subject below.
        let ExecutionSubject::System {
            assembly,
            package_instance,
        } = self.target.subject
        else {
            unreachable!("ordinary creator identity is minted only for SYSTEM targets");
        };
        hasher.update(&assembly.raw().to_le_bytes());
        hasher.update(&package_instance.raw().to_le_bytes());
        hasher.update(&self.target.package_instance.raw().to_le_bytes());
    }

    pub(super) fn matches_seal(self, seal: InitialLayoutSeal) -> bool {
        seal.launch_operation == self.launch
            && seal.assembly_revision == self.assembly
            && matches!(seal.pager, InitialPagerMode::ServicePager(binding) if binding.pager == self.mm)
            && seal.boot_import_window.is_none()
    }

    pub(super) fn matches_charge(self, charge: ChargeOwner) -> bool {
        charge.subject == self.target.subject
            && charge.workspace == self.target.workspace.workspace
            && charge.package_instance == self.target.package_instance
    }

    pub(super) fn matches_caller<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
    >(
        self,
        caller: Option<ObjectRef>,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
    ) -> bool {
        caller == Some(self.assembler)
            && lifecycle
                .start_fact(self.assembler)
                .is_ok_and(|start| start.lifecycle_epoch == self.assembler_epoch)
    }

    pub(super) fn matches_prepare(
        self,
        authority: ObjectRef,
        authority_epoch: u32,
        scope: LaunchAuthorityScope,
        descriptor: StartPrepareDescriptor,
    ) -> bool {
        self.authority == authority
            && self.authority_epoch == authority_epoch
            && self.launch == descriptor.launch_operation
            && self.assembly == descriptor.assembly_revision
            && self.target.subject == scope.subject
            && self.target.workspace == scope.workspace
            && self.target.package_instance == descriptor.package_instance
    }
}

/// Move-only local resource lease. A retained observation cannot recreate it from selectors.
/// It remains with the original runtime operation across refusal, lost reply or MM death.
#[must_use = "retain the creator lease until original custody moves or terminal resources close"]
#[derive(Debug)]
pub(crate) struct OrdinaryCreatorLease {
    identity: OrdinaryCreatorIdentity,
    address_space: AddressSpaceId,
}

impl OrdinaryCreatorLease {
    pub(crate) const fn address_space(&self) -> AddressSpaceId {
        self.address_space
    }

    pub(crate) const fn address_space_object(&self) -> ObjectRef {
        ObjectRef {
            kind: HandleType::AddressSpace,
            slot: self.address_space.slot,
            generation: self.address_space.generation,
        }
    }
}

impl MemoryControlAuthority {
    /// Trusted runtime primitive, not a wire dispatcher. Recheck the original Active MM owner
    /// before allocating any target resource; a stale held Active observation cannot create.
    pub(crate) fn begin_ordinary_launch_address_space<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
    >(
        &self,
        lifecycle: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        active: ActiveMemoryControlFact,
        assembler: ObjectRef,
        authority_handle: RawHandle,
        launch: LaunchOperationId,
        now: Deadline,
    ) -> Result<OrdinaryCreatorLease, KernelStatus> {
        if self.active_fact(active.object(), active.start())? != active
            || lifecycle.start_fact(active.start().process)? != active.start()
        {
            return Err(KernelStatus::StalePermit);
        }
        lifecycle.begin_ordinary_creator(active, assembler, authority_handle, launch, now)
    }
}

impl<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
    > StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>
{
    fn begin_ordinary_creator(
        &mut self,
        active: ActiveMemoryControlFact,
        assembler: ObjectRef,
        authority_handle: RawHandle,
        launch: LaunchOperationId,
        now: Deadline,
    ) -> Result<OrdinaryCreatorLease, KernelStatus> {
        let assembler_start = self.start_fact(assembler)?;
        if assembler == active.start().process {
            return Err(KernelStatus::OperationDenied);
        }
        let capability = *self.handles(assembler)?.resolve(
            authority_handle,
            HandleType::LaunchAuthority,
            Rights::NONE,
        )?;
        if capability.is_borrowed() {
            return Err(KernelStatus::OperationDenied);
        }
        let slot = self.locate_launch_authority(capability.object)?;
        let (scope, authority_epoch) = match self.authorities[slot] {
            LaunchAuthoritySlot::Occupied {
                scope,
                revocation_epoch,
                ..
            } => (scope, revocation_epoch),
            _ => return Err(KernelStatus::OperationDenied),
        };
        let ExecutionSubject::System {
            assembly,
            package_instance,
        } = scope.subject
        else {
            return Err(KernelStatus::OperationDenied);
        };
        if scope.issuer != IssuerClass::Assembler
            || scope.workspace != assembler_start.context.workspace
            || scope.deadline.clock_epoch != now.clock_epoch
            || now.ticks >= scope.deadline.ticks
        {
            return Err(KernelStatus::OperationDenied);
        }
        // Exact child custody must belong to the actual assembler, including its current
        // issuer revocation. Closing an issuer cannot authorize a new resource operation.
        let parent = self
            .system_launch_parent(capability.object)
            .ok_or(KernelStatus::OperationDenied)?;
        self.system_launch_issuer_revocation(assembler, parent.issuer())?;
        self.preflight_system_launch_charge(Some(parent), 0, 0)?;

        let identity = OrdinaryCreatorIdentity {
            memory_control: active.object(),
            control_epoch: active.control_epoch(),
            mm: active.start().process,
            mm_epoch: active.start().lifecycle_epoch,
            assembler,
            assembler_epoch: assembler_start.lifecycle_epoch,
            authority: capability.object,
            authority_epoch,
            launch,
            assembly,
            target: ExecutionContext {
                subject: scope.subject,
                workspace: scope.workspace,
                package_instance,
            },
        };
        // The same operation cannot allocate a second target while the first retains custody.
        if self.address_spaces.iter().any(|space| match space {
            AddressSpaceSlot::Building {
                creator: Some(found),
                ..
            }
            | AddressSpaceSlot::InitialLayoutSealed {
                creator: Some(found),
                ..
            } => found.authority == identity.authority && found.launch == identity.launch,
            _ => false,
        }) || self.launch_operation_in_use(identity.authority, identity.launch)
        {
            return Err(KernelStatus::AlreadyCompleted);
        }
        let object = self.address_space_begin()?;
        let AddressSpaceSlot::Building { creator, .. } =
            &mut self.address_spaces[object.slot as usize]
        else {
            unreachable!("fresh AddressSpace is Building");
        };
        *creator = Some(identity);
        Ok(OrdinaryCreatorLease {
            identity,
            address_space: AddressSpaceId::new(object.slot, object.generation).unwrap(),
        })
    }

    /// The held original lease survives MM/assembler death and deadline expiry. Cleanup must
    /// not require a new Active/Live provider, but must still prove exact unmoved AS custody.
    pub(crate) fn validate_ordinary_creator_custody(
        &self,
        lease: &OrdinaryCreatorLease,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_address_space(lease.address_space)?;
        match self.address_spaces[slot] {
            AddressSpaceSlot::Building {
                creator: Some(found),
                ..
            }
            | AddressSpaceSlot::InitialLayoutSealed {
                creator: Some(found),
                ..
            } if found == lease.identity => Ok(()),
            _ => Err(KernelStatus::OperationDenied),
        }
    }

    /// Consume only the original assembler's authoritative local table. The legacy external
    /// table entry cannot bypass this caller lineage for an AS with creator custody.
    pub(crate) fn start_prepare_ordinary_creator(
        &mut self,
        assembler: ObjectRef,
        authority_handle: RawHandle,
        words: &[u64],
        address_space_handle: RawHandle,
        now: Deadline,
    ) -> Result<PreparedLaunch, KernelStatus> {
        self.start_fact(assembler)?;
        let capability = *self.handles(assembler)?.resolve(
            authority_handle,
            HandleType::LaunchAuthority,
            Rights::NONE,
        )?;
        if capability.is_borrowed() {
            return Err(KernelStatus::OperationDenied);
        }
        self.start_prepare_core::<H>(
            None,
            Some(assembler),
            capability.object,
            words,
            address_space_handle,
            TransferMode::Move,
            now,
        )
    }

    /// Identity for the original resident transactions, minted only from retained custody and
    /// the exact immutable seal. This key is not a Process/Exit or a Native cancellation grant.
    pub(crate) fn ordinary_creator_teardown_key(
        &self,
        lease: &OrdinaryCreatorLease,
    ) -> Result<ResidentTeardownKey, KernelStatus> {
        self.validate_ordinary_creator_custody(lease)?;
        let slot = lease.address_space.slot as usize;
        let AddressSpaceSlot::InitialLayoutSealed { layout, .. } = self.address_spaces[slot] else {
            return Err(KernelStatus::WrongState);
        };
        Ok(ResidentTeardownKey::ordinary_creator(
            lease.identity,
            lease.address_space,
            initial_layout_seal_digest(&layout.seal),
        ))
    }
}
