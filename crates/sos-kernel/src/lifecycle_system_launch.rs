//! Internal F1 SYSTEM issuer accounting in the original LA table and launch permits.
//! Machine-approved BootRoot factory delivery and exact one-level child accounting.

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
    pub checked_source: Option<[u8;32]>,
}

/// One-level parent snapshot retained by the original permit after child-slot recycling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SystemLaunchParent {
    issuer: ObjectRef,
    revocation_epoch: u32,
}

impl SystemLaunchParent {
    pub(crate) const fn issuer(self) -> ObjectRef {
        self.issuer
    }

    pub(crate) const fn revocation_epoch(self) -> u32 {
        self.revocation_epoch
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BootSystemIssuerReservation {
    boot_generation: BootGenerationId,
    role: RootRoleId,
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
    pub(crate) fn preflight_boot_launch_authority_capacity(
        &self,
        required: u32,
    ) -> Result<(), KernelStatus> {
        let available = self
            .authorities
            .iter()
            .filter(|slot| matches!(slot, LaunchAuthoritySlot::Vacant { .. }))
            .count();
        if usize::try_from(required).is_ok_and(|required| required <= available) {
            Ok(())
        } else {
            Err(KernelStatus::ResourceExhausted)
        }
    }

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

    pub(super) fn preflight_boot_system_issuer_custody(
        &self,
        issuer: Option<ObjectRef>,
        owner: ObjectRef,
        boot_generation: BootGenerationId,
        role: RootRoleId,
    ) -> Result<(), KernelStatus> {
        if self
            .preflight_boot_system_issuer_reservation(issuer, owner, boot_generation, role)
            .is_ok()
        {
            return Ok(());
        }
        let issuer = issuer.ok_or(KernelStatus::StalePermit)?;
        let slot = self
            .locate_system_launch_issuer(issuer)
            .map_err(|_| KernelStatus::StalePermit)?;
        if matches!(self.authorities[slot], LaunchAuthoritySlot::SystemIssuer {
            boot_reservation: Some(found), scope, ..
        } if found == (BootSystemIssuerReservation { boot_generation, role }) && scope.owner == owner)
        {
            Ok(())
        } else {
            Err(KernelStatus::StalePermit)
        }
    }

    /// Only the protected source's exact machine approval may produce a Prepared factory.
    pub(crate) fn prepare_boot_system_issuer_handle(
        &mut self,
        draft: &BootRootLaunchDraft,
        approval: &crate::boot_generation::BootInitialHandleGrantApproval<'_>,
        bounds: GrantBounds,
    ) -> Result<PreparedBootInitialHandle, KernelStatus> {
        self.validate_boot_launch_draft(draft)?;
        let profile = approval
            .system_issuer_profile()
            .ok_or(KernelStatus::OperationDenied)?;
        let intent = approval.intent();
        if !profile.is_well_formed()
            || intent.source_kind != shared::boot_root::BootHandleSourceKind::SystemLaunchIssuer
            || approval.root_role() != draft.role
            || profile.owner_role_id != draft.role.raw()
            || profile.workspace_id != draft.context.workspace.workspace.raw()
            || profile.workspace_generation != draft.context.workspace.generation
            || bounds.rights.bits() != shared::kernel_abi::LAUNCH_AUTHORITY_RIGHT_NARROW_SYSTEM
            || bounds.operation_budget_ceiling != 1
            || bounds.delegation_depth != 0
            || bounds.deadline.ticks == 0
            || bounds.deadline.clock_epoch == 0
        {
            return Err(KernelStatus::OperationDenied);
        }
        let issuer = draft.system_issuer.ok_or(KernelStatus::OperationDenied)?;
        self.preflight_boot_system_issuer_reservation(
            Some(issuer),
            draft.process,
            draft.boot_generation,
            draft.role,
        )?;
        if !matches!(self.authorities[issuer.slot as usize], LaunchAuthoritySlot::BootIssuerReserved {
            child_budget, ..
        } if child_budget == profile.child_ceiling)
        {
            return Err(KernelStatus::OperationDenied);
        }
        let prepared = PreparedBootInitialHandle::from_typed_producer(
            intent.target_slot,
            issuer,
            GrantCeiling::new(
                bounds,
                RevocationStamp::new(object_revocation_authority(issuer)?, 0),
            ),
        )?;
        self.authorities[issuer.slot as usize] = LaunchAuthoritySlot::SystemIssuer {
            generation: issuer.generation,
            boot_reservation: Some(BootSystemIssuerReservation {
                boot_generation: draft.boot_generation,
                role: draft.role,
            }),
            revocation_epoch: 0,
            closing: false,
            children: 0,
            drafts_remaining: profile.draft_ceiling,
            staged: 0,
            scope: SystemLaunchIssuerScope {
                checked_source: profile.checked_source,
                owner: draft.process,
                workspace: draft.context.workspace,
                abi_revision: profile.kernel_abi_revision,
                execution_class: profile.execution_class,
                deadline: AbsoluteDeadline::new(bounds.deadline.ticks, bounds.deadline.clock_epoch),
                child_budget: profile.child_ceiling,
                draft_budget: profile.draft_ceiling,
                resource_budget: profile.staged_ceiling,
            },
        };
        Ok(prepared)
    }

    pub(super) fn preflight_return_boot_system_issuer(
        &self,
        draft: &BootRootLaunchDraft,
        issuer: ObjectRef,
    ) -> Result<(), KernelStatus> {
        if draft.system_issuer != Some(issuer) {
            return Err(KernelStatus::OperationDenied);
        }
        let slot = self.locate_system_launch_issuer(issuer)?;
        if matches!(self.authorities[slot], LaunchAuthoritySlot::SystemIssuer {
            boot_reservation: Some(reservation), scope, revocation_epoch: 0,
            closing: false, children: 0, staged: 0, drafts_remaining, ..
        } if reservation.boot_generation == draft.boot_generation && reservation.role == draft.role
            && scope.owner == draft.process && scope.workspace == draft.context.workspace
            && drafts_remaining == scope.draft_budget)
        {
            Ok(())
        } else {
            Err(KernelStatus::OperationDenied)
        }
    }

    pub(super) fn commit_return_boot_system_issuer(&mut self, issuer: ObjectRef) {
        let LaunchAuthoritySlot::SystemIssuer {
            boot_reservation: Some(reservation),
            scope,
            ..
        } = self.authorities[issuer.slot as usize]
        else {
            unreachable!("typed producer return fixed the exact factory");
        };
        self.authorities[issuer.slot as usize] = LaunchAuthoritySlot::BootIssuerReserved {
            generation: issuer.generation,
            boot_generation: reservation.boot_generation,
            role: reservation.role,
            owner: scope.owner,
            child_budget: scope.child_budget,
        };
    }

    pub(crate) fn system_launch_issuer_revocation(
        &self,
        owner: ObjectRef,
        issuer: ObjectRef,
    ) -> Result<RevocationStamp, KernelStatus> {
        let slot = self.locate_system_launch_issuer(issuer)?;
        let LaunchAuthoritySlot::SystemIssuer {
            scope,
            revocation_epoch,
            closing,
            ..
        } = self.authorities[slot]
        else {
            unreachable!();
        };
        if scope.owner != owner || closing {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(RevocationStamp::new(
            object_revocation_authority(issuer)?,
            u64::from(revocation_epoch),
        ))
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
            boot_reservation: None,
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
        let (parent_slot, slot, next_generation, revocation_epoch) = self
            .preflight_system_launch_derivation(
                caller,
                issuer,
                requested,
                now,
                table.available(),
            )?;
        let child = self.commit_system_launch_derivation(
            parent_slot,
            slot,
            next_generation,
            revocation_epoch,
            issuer,
            requested,
        );
        Ok(install_kernel_handle(table, child)
            .expect("same-gate result capacity preflight reserved this child handle"))
    }

    pub(crate) fn derive_system_launch_authority_for_process(
        &mut self,
        caller: ObjectRef,
        issuer: ObjectRef,
        descriptor: shared::kernel_abi::SystemLaunchNarrowDescriptor,
        now: Deadline,
    ) -> Result<RawHandle, KernelStatus> {
        let process_slot = self.locate_process(caller)?;
        let parent_slot = self.locate_system_launch_issuer(issuer)?;
        let LaunchAuthoritySlot::SystemIssuer { scope, .. } = self.authorities[parent_slot] else {
            unreachable!();
        };
        let deadline = if descriptor.deadline.ticks == 0 && descriptor.deadline.clock_epoch == 0 {
            scope.deadline
        } else {
            descriptor.deadline
        };
        let requested = LaunchAuthorityScope {
            issuer: IssuerClass::Assembler,
            subject: ExecutionSubject::System {
                assembly: AssemblyRevision::new(descriptor.assembly_revision)
                    .ok_or(KernelStatus::InvalidDescriptor)?,
                package_instance: PackageInstanceId::new(descriptor.package_instance)
                    .ok_or(KernelStatus::InvalidDescriptor)?,
            },
            workspace: scope.workspace,
            abi_revision: scope.abi_revision,
            execution_class: scope.execution_class,
            deadline,
            draft_budget: descriptor.draft_ceiling,
            resource_budget: descriptor.staged_ceiling,
        };
        let (parent_slot, slot, next_generation, revocation_epoch) = self
            .preflight_system_launch_derivation(
                caller,
                issuer,
                requested,
                now,
                self.publication.handles(process_slot).available(),
            )?;
        let child = self.commit_system_launch_derivation(
            parent_slot,
            slot,
            next_generation,
            revocation_epoch,
            issuer,
            requested,
        );
        Ok(
            install_kernel_handle(self.publication.handles_mut(process_slot), child)
                .expect("same-gate child result preflight fixed the original table"),
        )
    }

    pub(crate) fn system_launch_issuer_deadline(
        &self,
        caller: ObjectRef,
        issuer: ObjectRef,
    ) -> Result<AbsoluteDeadline, KernelStatus> {
        let slot = self.locate_system_launch_issuer(issuer)?;
        let LaunchAuthoritySlot::SystemIssuer { scope, .. } = self.authorities[slot] else {
            unreachable!();
        };
        if scope.owner != caller {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(scope.deadline)
    }

    pub(crate) fn system_launch_checked_source(&self, issuer:ObjectRef) -> Result<Option<[u8;32]>,KernelStatus> {
        let slot=self.locate_system_launch_issuer(issuer)?;
        match self.authorities[slot] {
            LaunchAuthoritySlot::SystemIssuer {scope,..}=>Ok(scope.checked_source),
            _=>Err(KernelStatus::StalePermit),
        }
    }

    fn preflight_system_launch_derivation(
        &self,
        caller: ObjectRef,
        issuer: ObjectRef,
        requested: LaunchAuthorityScope,
        now: Deadline,
        available_handles: usize,
    ) -> Result<(usize, usize, u32, u32), KernelStatus> {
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
        if available_handles == 0 {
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
        Ok((parent_slot, slot, next_generation, revocation_epoch))
    }

    fn commit_system_launch_derivation(
        &mut self,
        parent_slot: usize,
        slot: usize,
        next_generation: u32,
        revocation_epoch: u32,
        issuer: ObjectRef,
        requested: LaunchAuthorityScope,
    ) -> ObjectRef {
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
        child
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

    #[cfg(test)]
    pub(crate) fn system_issuer_usage_for_test(
        &self,
        issuer: ObjectRef,
    ) -> Result<(u32, u32, u32, bool), KernelStatus> {
        let slot = self.locate_system_launch_issuer(issuer)?;
        match self.authorities[slot] {
            LaunchAuthoritySlot::SystemIssuer {
                children, drafts_remaining, staged, closing, ..
            } => Ok((children, drafts_remaining, staged, closing)),
            _ => unreachable!("the original typed locator fixed the issuer slot"),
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

    /// Active Close requires all Prepared/staging obligations to have completed.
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
        for slot in 0..A {
            let LaunchAuthoritySlot::Occupied {
                generation,
                system_parent: Some(parent),
                ..
            } = self.authorities[slot]
            else {
                continue;
            };
            let Ok(parent_slot) = self.locate_system_launch_issuer(parent.issuer) else {
                continue;
            };
            if !matches!(self.authorities[parent_slot], LaunchAuthoritySlot::SystemIssuer { scope, .. } if scope.owner == owner)
            {
                continue;
            }
            let child =
                ObjectRef::new(HandleType::LaunchAuthority, slot as u32, generation).unwrap();
            // Owner termination ends authorization. Each Prepared/Consumed/Aborted permit
            // retains its original parent debit independently of this child generation.
            self.revoke_launch_authority(child)
                .expect("owner freeze fixed the original child");
        }
        // A published root's association is custody, not an outstanding target debit. The
        // issuer may already have been closed and its slot reused; clear only the root link.
        for permit in &self.permits {
            if let PermitSlot::Consumed {
                fact, authority, ..
            } = *permit
            {
                if fact.process == owner
                    && matches!(fact.issuer, PermitIssuer::BootServiceSet { .. })
                {
                    if let LaunchAuthoritySlot::Occupied {
                        generation,
                        boot_system_issuer,
                        ..
                    } = &mut self.authorities[authority.slot as usize]
                    {
                        if *generation == authority.generation {
                            *boot_system_issuer = None;
                        }
                    }
                }
            }
        }
    }

    pub(super) fn preflight_owned_system_launch_close(
        &self,
        _owner: ObjectRef,
        object: ObjectRef,
    ) -> Result<(), KernelStatus> {
        self.preflight_system_launch_final_release(object)?;
        if let LaunchAuthoritySlot::Occupied {
            generation,
            scope: LaunchAuthorityScope { issuer: IssuerClass::Assembler, .. },
            staged,
            ..
        } = self.authorities[object.slot as usize]
        {
            if generation == object.generation && (staged != 0
                || self.permits.iter().any(|permit|
                    matches!(permit, PermitSlot::Prepared { authority, .. } if *authority == object)))
            {
                return Err(KernelStatus::OperationDenied);
            }
        }
        Ok(())
    }

    /// D90 retires the sole local authority observation without waiting for another
    /// coordinator. Its permits retain all target debit until their own terminal settlement.
    pub(super) fn preflight_system_launch_final_release(
        &self,
        object: ObjectRef,
    ) -> Result<(), KernelStatus> {
        locate_kind(object, HandleType::LaunchAuthority, A)?;
        match self.authorities[object.slot as usize] {
            LaunchAuthoritySlot::SystemIssuer { generation, .. }
                if generation == object.generation =>
            {
                Ok(())
            }
            LaunchAuthoritySlot::Occupied {
                generation,
                system_parent: Some(_),
                ..
            } if generation == object.generation => Ok(()),
            LaunchAuthoritySlot::Occupied { generation, scope: LaunchAuthorityScope {
                issuer: IssuerClass::Assembler, subject: ExecutionSubject::User(_), .. }, .. }
                if generation == object.generation => Ok(()),
            LaunchAuthoritySlot::Occupied { generation, .. }
            | LaunchAuthoritySlot::SystemIssuer { generation, .. }
            | LaunchAuthoritySlot::BootReserved { generation, .. }
            | LaunchAuthoritySlot::BootIssuerReserved { generation, .. }
                if generation == object.generation =>
            {
                Err(KernelStatus::OperationDenied)
            }
            _ => Ok(()), // A stale local observation cannot act on a reused authority slot.
        }
    }

    pub(super) fn commit_owned_system_launch_close(&mut self, object: ObjectRef) {
        match self.authorities[object.slot as usize] {
            LaunchAuthoritySlot::SystemIssuer { generation, .. }
                if generation == object.generation =>
            {
                self.close_system_launch_issuer(object)
                    .expect("typed close fixed the exact issuer");
            }
            LaunchAuthoritySlot::Occupied {
                generation,
                system_parent: Some(_),
                ..
            } if generation == object.generation => {
                self.revoke_launch_authority(object)
                    .expect("typed final release fixed the exact child generation");
            }
            LaunchAuthoritySlot::Occupied { generation, scope: LaunchAuthorityScope {
                issuer: IssuerClass::Assembler, subject: ExecutionSubject::User(_), .. }, .. }
                if generation == object.generation => {
                    self.revoke_launch_authority(object).expect("typed User authority final release");
                }
            _ => {}
        }
    }

    pub(crate) fn close_local_system_launch_authority(
        &mut self,
        owner: ObjectRef,
        handle: RawHandle,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_process(owner)?;
        let object = self
            .publication
            .handles(slot)
            .resolve(handle, HandleType::LaunchAuthority, Rights::NONE)?
            .object;
        self.preflight_owned_system_launch_close(owner, object)?;
        let released = self
            .publication
            .handles_mut(slot)
            .take_launch_authority_observation(handle)?;
        assert_eq!(released, object);
        self.commit_owned_system_launch_close(object);
        Ok(())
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
