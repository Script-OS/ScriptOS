//! Internal F1 SYSTEM issuer accounting in the original LA table and launch permits.
//! These trusted methods have no Native route or machine initial-capability producer yet.

use super::*;

/// Supplied by a trusted kernel owner, never decoded as a caller's authority claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SystemLaunchIssuerScope {
    pub owner: ObjectRef,
    pub workspace: WorkspaceGeneration,
    pub abi_revision: u32,
    pub execution_class: ExecutionClass,
    pub deadline: AbsoluteDeadline,
    pub child_budget: u32,
    pub draft_budget: u32,
    pub resource_budget: u32,
}

/// One-level parent snapshot retained by the original permit after child-slot recycling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SystemLaunchParent {
    issuer: ObjectRef,
    revocation_epoch: u32,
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
    /// Attach capacity to the original move-only BootRoot reservation before any layout or
    /// publication. This is not machine policy approval and cannot mint a Prepared issuer.
    #[allow(dead_code)]
    pub(crate) fn reserve_boot_system_launch_issuer_capacity(
        &mut self,
        root: &mut PreparedBootLaunchCapacity,
        child_budget: u32,
    ) -> Result<(), KernelStatus> {
        if child_budget == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        self.preflight_boot_root_launch_capacity_abort(root)?;
        if root.system_issuer.is_some() {
            return Err(KernelStatus::OperationDenied);
        }
        let available = self
            .authorities
            .iter()
            .filter(|slot| matches!(slot, LaunchAuthoritySlot::Vacant { .. }))
            .count();
        // Reserve this issuer while retaining space for its independently bounded children.
        // Full generation demand must still be approved by the later machine source joint gate.
        let required = usize::try_from(child_budget)
            .ok()
            .and_then(|n| n.checked_add(1))
            .ok_or(KernelStatus::ResourceExhausted)?;
        if available < required {
            return Err(KernelStatus::ResourceExhausted);
        }
        let slot = self
            .authorities
            .iter()
            .position(|slot| matches!(slot, LaunchAuthoritySlot::Vacant { .. }))
            .expect("issuer and child capacity was preflighted");
        let LaunchAuthoritySlot::Vacant { next_generation } = self.authorities[slot] else {
            unreachable!();
        };
        let issuer = ObjectRef::new(HandleType::LaunchAuthority, slot as u32, next_generation)
            .ok_or(KernelStatus::ResourceExhausted)?;
        self.authorities[slot] = LaunchAuthoritySlot::BootIssuerReserved {
            generation: next_generation,
            boot_generation: root.boot_generation,
            role: root.role,
            owner: root.process,
            child_budget,
        };
        let LaunchAuthoritySlot::BootReserved { system_issuer, .. } =
            &mut self.authorities[root.authority_slot]
        else {
            unreachable!();
        };
        *system_issuer = Some(issuer);
        root.system_issuer = Some(issuer);
        Ok(())
    }

    pub(super) fn preflight_boot_system_issuer_reservation(
        &self,
        issuer: Option<ObjectRef>,
        owner: ObjectRef,
        boot_generation: BootGenerationId,
        role: RootRoleId,
    ) -> Result<(), KernelStatus> {
        let Some(issuer) = issuer else {
            return Ok(());
        };
        locate_kind(issuer, HandleType::LaunchAuthority, A)
            .map_err(|_| KernelStatus::StalePermit)?;
        if matches!(self.authorities[issuer.slot as usize],
            LaunchAuthoritySlot::BootIssuerReserved {
                generation, boot_generation: found_boot, role: found_role,
                owner: found_owner, child_budget,
            } if generation == issuer.generation && found_boot == boot_generation
                && found_role == role && found_owner == owner && child_budget != 0)
        {
            Ok(())
        } else {
            Err(KernelStatus::StalePermit)
        }
    }

    /// The original whole-root StartFailed preflight has already fixed this reservation.
    pub(super) fn commit_boot_system_issuer_reservation_cancel(
        &mut self,
        root_authority: ObjectRef,
        issuer: Option<ObjectRef>,
        owner: ObjectRef,
    ) {
        let Some(issuer) = issuer else {
            return;
        };
        let (boot_generation, role) = match self.authorities[root_authority.slot as usize] {
            LaunchAuthoritySlot::Occupied {
                generation,
                boot_system_issuer: Some(found),
                scope:
                    LaunchAuthorityScope {
                        subject:
                            ExecutionSubject::BootRoot {
                                generation: boot,
                                role,
                            },
                        ..
                    },
                ..
            } if generation == root_authority.generation && found == issuer => (boot, role),
            _ => unreachable!("same-gate root failure fixed the exact issuer reservation"),
        };
        self.preflight_boot_system_issuer_reservation(Some(issuer), owner, boot_generation, role)
            .expect("same-gate failure preflight fixed the original owner and generation");
        self.recycle_launch_authority_slot(issuer.slot as usize, issuer.generation);
        let LaunchAuthoritySlot::Occupied {
            boot_system_issuer, ..
        } = &mut self.authorities[root_authority.slot as usize]
        else {
            unreachable!();
        };
        *boot_system_issuer = None;
    }

    /// Trusted internal mint only. Machine reservation/delivery remains a separate joint gate.
    #[allow(dead_code)]
    pub(crate) fn mint_system_launch_issuer(
        &mut self,
        scope: SystemLaunchIssuerScope,
    ) -> Result<ObjectRef, KernelStatus> {
        if scope.owner.kind != HandleType::Process
            || scope.workspace.generation == 0
            || scope.abi_revision != KERNEL_ABI_REVISION
            || scope.execution_class != ExecutionClass::NativeRv64Integer
            || !scope.deadline.is_well_formed()
            || scope.child_budget == 0
            || scope.draft_budget == 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if self.start_fact(scope.owner)?.context.workspace != scope.workspace {
            return Err(KernelStatus::OperationDenied);
        }
        let slot = self
            .authorities
            .iter()
            .position(|s| matches!(s, LaunchAuthoritySlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let LaunchAuthoritySlot::Vacant { next_generation } = self.authorities[slot] else {
            unreachable!();
        };
        self.authorities[slot] = LaunchAuthoritySlot::SystemIssuer {
            generation: next_generation,
            revocation_epoch: 0,
            closing: false,
            children: 0,
            drafts_remaining: scope.draft_budget,
            staged: 0,
            scope,
        };
        Ok(ObjectRef::new(HandleType::LaunchAuthority, slot as u32, next_generation).unwrap())
    }

    /// Preflight every effect before jointly installing one exact child and caller handle.
    /// The existing scope argument is checked against the sealed issuer, not accepted as approval.
    #[allow(dead_code)]
    pub(crate) fn derive_system_launch_authority<const N: usize>(
        &mut self,
        table: &mut HandleTable<N>,
        caller: ObjectRef,
        issuer: ObjectRef,
        requested: LaunchAuthorityScope,
        now: Deadline,
    ) -> Result<RawHandle, KernelStatus> {
        let parent_slot = self.locate_system_launch_issuer(issuer)?;
        let LaunchAuthoritySlot::SystemIssuer {
            scope,
            revocation_epoch,
            closing,
            children,
            ..
        } = self.authorities[parent_slot]
        else {
            unreachable!();
        };
        if closing || caller != scope.owner {
            return Err(KernelStatus::OperationDenied);
        }
        if self.start_fact(caller)?.context.workspace != scope.workspace {
            return Err(KernelStatus::OperationDenied);
        }
        if requested.abi_revision != scope.abi_revision {
            return Err(KernelStatus::AbiRevisionMismatch);
        }
        if !requested.is_well_formed()
            || requested.issuer != IssuerClass::Assembler
            || !matches!(requested.subject, ExecutionSubject::System { .. })
            || requested.workspace != scope.workspace
            || requested.execution_class != scope.execution_class
            || requested.draft_budget == 0
            || requested.draft_budget > scope.draft_budget
            || requested.resource_budget > scope.resource_budget
            || requested.deadline.ticks > scope.deadline.ticks
        {
            return Err(KernelStatus::OperationDenied);
        }
        if now.clock_epoch != scope.deadline.clock_epoch
            || requested.deadline.clock_epoch != scope.deadline.clock_epoch
        {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        if now.ticks >= requested.deadline.ticks {
            return Err(KernelStatus::DeadlineExceeded);
        }
        if children >= scope.child_budget {
            return Err(KernelStatus::ResourceExhausted);
        }
        if table.available() == 0 {
            return Err(KernelStatus::HandleTableFull);
        }
        let slot = self
            .authorities
            .iter()
            .position(|s| matches!(s, LaunchAuthoritySlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let LaunchAuthoritySlot::Vacant { next_generation } = self.authorities[slot] else {
            unreachable!();
        };
        let child = ObjectRef::new(HandleType::LaunchAuthority, slot as u32, next_generation)
            .expect("original authority generation is nonzero");
        self.authorities[slot] = LaunchAuthoritySlot::Occupied {
            generation: next_generation,
            revocation_epoch: 0,
            drafts_remaining: requested.draft_budget,
            staged: 0,
            scope: requested,
            system_parent: Some(SystemLaunchParent {
                issuer,
                revocation_epoch,
            }),
            boot_system_issuer: None,
        };
        let LaunchAuthoritySlot::SystemIssuer { children, .. } = &mut self.authorities[parent_slot]
        else {
            unreachable!();
        };
        *children += 1;
        Ok(install_kernel_handle(table, child)
            .expect("same-gate result capacity preflight reserved this child handle"))
    }

    fn locate_system_launch_issuer(&self, issuer: ObjectRef) -> Result<usize, KernelStatus> {
        locate_kind(issuer, HandleType::LaunchAuthority, A)?;
        match self.authorities[issuer.slot as usize] {
            LaunchAuthoritySlot::SystemIssuer { generation, .. }
                if generation == issuer.generation =>
            {
                Ok(issuer.slot as usize)
            }
            LaunchAuthoritySlot::SystemIssuer { .. }
            | LaunchAuthoritySlot::Vacant { .. }
            | LaunchAuthoritySlot::Retired => Err(KernelStatus::StaleHandle),
            _ => Err(KernelStatus::OperationDenied),
        }
    }

    pub(super) fn system_launch_parent(&self, authority: ObjectRef) -> Option<SystemLaunchParent> {
        match self.authorities[authority.slot as usize] {
            LaunchAuthoritySlot::Occupied { system_parent, .. } => system_parent,
            _ => None,
        }
    }

    pub(super) fn preflight_system_launch_charge(
        &self,
        parent: Option<SystemLaunchParent>,
        drafts: u32,
        staged_add: u32,
    ) -> Result<(), KernelStatus> {
        let Some(parent) = parent else {
            return Ok(());
        };
        let slot = self
            .locate_system_launch_issuer(parent.issuer)
            .map_err(|_| KernelStatus::StalePermit)?;
        let LaunchAuthoritySlot::SystemIssuer {
            revocation_epoch,
            closing,
            drafts_remaining,
            staged,
            scope,
            ..
        } = self.authorities[slot]
        else {
            unreachable!();
        };
        if closing || revocation_epoch != parent.revocation_epoch {
            return Err(KernelStatus::StalePermit);
        }
        if self.start_fact(scope.owner)?.context.workspace != scope.workspace {
            return Err(KernelStatus::OperationDenied);
        }
        if drafts_remaining < drafts
            || staged
                .checked_add(staged_add)
                .is_none_or(|n| n > scope.resource_budget)
        {
            return Err(KernelStatus::ResourceExhausted);
        }
        Ok(())
    }

    pub(super) fn commit_system_launch_charge(
        &mut self,
        parent: Option<SystemLaunchParent>,
        drafts: u32,
        staged_add: u32,
    ) {
        let Some(parent) = parent else {
            return;
        };
        let slot = self
            .locate_system_launch_issuer(parent.issuer)
            .expect("same-gate preflight fixed the issuer generation");
        let LaunchAuthoritySlot::SystemIssuer {
            drafts_remaining,
            staged,
            ..
        } = &mut self.authorities[slot]
        else {
            unreachable!();
        };
        *drafts_remaining -= drafts;
        *staged += staged_add;
    }

    /// Terminal settlement deliberately ignores authorization epoch, expiry and owner liveness.
    pub(super) fn settle_system_launch_parent(
        &mut self,
        parent: Option<SystemLaunchParent>,
        drafts: u32,
        staged_release: u32,
    ) {
        let Some(parent) = parent else {
            return;
        };
        let Ok(slot) = self.locate_system_launch_issuer(parent.issuer) else {
            return;
        };
        let LaunchAuthoritySlot::SystemIssuer {
            drafts_remaining,
            staged,
            scope,
            ..
        } = &mut self.authorities[slot]
        else {
            unreachable!();
        };
        *drafts_remaining = drafts_remaining
            .checked_add(drafts)
            .filter(|n| *n <= scope.draft_budget)
            .expect("one original permit refund per target");
        *staged = staged
            .checked_sub(staged_release)
            .expect("original staged release cannot exceed the aggregate debit");
        self.finish_system_launch_issuer(slot);
    }

    fn finish_system_launch_issuer(&mut self, slot: usize) {
        if let LaunchAuthoritySlot::SystemIssuer {
            generation,
            closing: true,
            children: 0,
            drafts_remaining,
            staged: 0,
            scope,
            ..
        } = self.authorities[slot]
        {
            if drafts_remaining == scope.draft_budget {
                self.recycle_launch_authority_slot(slot, generation);
            }
        }
    }

    pub(super) fn recycle_launch_authority_slot(&mut self, slot: usize, generation: u32) {
        self.authorities[slot] = if generation == u32::MAX {
            LaunchAuthoritySlot::Retired
        } else {
            LaunchAuthoritySlot::Vacant {
                next_generation: generation + 1,
            }
        };
    }

    pub(super) fn release_system_launch_child(&mut self, parent: Option<SystemLaunchParent>) {
        let Some(parent) = parent else {
            return;
        };
        let Ok(slot) = self.locate_system_launch_issuer(parent.issuer) else {
            return;
        };
        let LaunchAuthoritySlot::SystemIssuer { children, .. } = &mut self.authorities[slot] else {
            unreachable!();
        };
        *children = children
            .checked_sub(1)
            .expect("child authority retires once");
        self.finish_system_launch_issuer(slot);
    }

    /// Internal typed retirement only; no existing Native MetaClose route is changed.
    #[allow(dead_code)]
    pub(crate) fn retire_system_launch_child(
        &mut self,
        child: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_launch_authority(child)?;
        let LaunchAuthoritySlot::Occupied {
            staged,
            system_parent: Some(_),
            ..
        } = self.authorities[slot]
        else {
            return Err(KernelStatus::OperationDenied);
        };
        if staged != 0
            || self
                .permits
                .iter()
                .any(|p| matches!(p, PermitSlot::Prepared { authority, .. } if *authority == child))
        {
            return Err(KernelStatus::OperationDenied);
        }
        self.revoke_launch_authority(child)
    }

    pub(crate) fn close_system_launch_issuer(
        &mut self,
        issuer: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_system_launch_issuer(issuer)?;
        let LaunchAuthoritySlot::SystemIssuer { closing, .. } = &mut self.authorities[slot] else {
            unreachable!();
        };
        *closing = true;
        self.finish_system_launch_issuer(slot);
        Ok(())
    }

    pub(super) fn close_system_launch_issuers_of(&mut self, owner: ObjectRef) {
        for slot in 0..A {
            if let LaunchAuthoritySlot::SystemIssuer {
                generation, scope, ..
            } = self.authorities[slot]
            {
                if scope.owner == owner {
                    self.close_system_launch_issuer(
                        ObjectRef::new(HandleType::LaunchAuthority, slot as u32, generation)
                            .unwrap(),
                    )
                    .expect("owner freeze fixed the exact issuer generation");
                }
            }
        }
    }

    pub(super) fn set_system_launch_issuer_epoch(
        &mut self,
        issuer: ObjectRef,
        epoch: u32,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_system_launch_issuer(issuer)?;
        let LaunchAuthoritySlot::SystemIssuer {
            revocation_epoch,
            closing,
            ..
        } = &mut self.authorities[slot]
        else {
            unreachable!();
        };
        if epoch <= *revocation_epoch {
            return Err(KernelStatus::OperationDenied);
        }
        *revocation_epoch = epoch;
        if epoch == u32::MAX {
            *closing = true;
            self.finish_system_launch_issuer(slot);
        }
        Ok(())
    }
}
