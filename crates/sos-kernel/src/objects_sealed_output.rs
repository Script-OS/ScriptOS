//! Cap-free readonly outputs share the original sealed-object table and cache backend.
//! No Package publication, Source handle, keeper, cross-AS borrowing or wire is created here.
//! The runtime joint must recheck the current creator/namespace before calling this mechanism.
use super::*;
use crate::lifecycle::OrdinaryInitialViewOwner;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryOutputId {
    pub(crate) slot: u32,
    pub(crate) generation: u32,
}

/// The owner is minted only by the original Building creator lease. It is a comparison
/// witness, not current-MM admission; a caller must retain the composite gate through effects.
/// These bytes describe a new relocated output, never authenticated input Package content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryOutputCreation {
    pub(crate) owner: OrdinaryInitialViewOwner,
    pub(crate) virtual_reservation: MemoryOperationRequest,
    pub(crate) residency: MemoryOperationRequest,
    pub(crate) byte_length: u64,
    pub(crate) object_hash: [u8; 32],
}

/// Borrowed proof from the original owner, not a caller-supplied seal flag. A
/// mutable Close cannot interleave while this proof still borrows the owner.
pub(crate) struct SealedOrdinaryOutputPage<'a> {
    id: OrdinaryOutputId,
    creation: &'a OrdinaryOutputCreation,
    page_index: u64,
}
impl SealedOrdinaryOutputPage<'_> {
    pub(crate) fn id(&self) -> OrdinaryOutputId { self.id }
    pub(crate) fn creation(&self) -> OrdinaryOutputCreation { *self.creation }
    pub(crate) fn page_index(&self) -> u64 { self.page_index }
}

/// Only a consumed real HS Cache Release in the original owner can mint this.
/// ACK must remain withheld while D130 accounts for the original detached pages.
pub(crate) struct ReleasedOrdinaryOutput<'a> {
    id: OrdinaryOutputId,
    creation: &'a OrdinaryOutputCreation,
}
impl ReleasedOrdinaryOutput<'_> {
    pub(crate) fn id(&self) -> OrdinaryOutputId { self.id }
    pub(crate) fn creation(&self) -> OrdinaryOutputCreation { *self.creation }
}

impl OrdinaryOutputCreation {
    pub(crate) fn validate(self) -> Result<(), KernelStatus> {
        let v = self.virtual_reservation;
        let r = self.residency;
        if self.byte_length == 0
            || self.byte_length % 4096 != 0
            || self.object_hash == [0; 32]
            || v.method
                != (MemoryMethod::VirtualReserve {
                    guard_low_pages: 0,
                    guard_high_pages: 0,
                })
            || !matches!(r.method, MemoryMethod::CacheResident { .. })
            || v.operation_id >= r.operation_id
            || v.range.base_page != 0
            || v.range.page_count != self.byte_length / 4096
            || (MemoryOperationRequest {
                operation_id: r.operation_id,
                method: r.method,
                ..v
            }) != r
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        for request in [v, r] {
            shared::workspace_memory_gateway::WorkspaceMemoryPage::request(
                WorkspaceMemoryAction::Prepare,
                request,
            )
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        }
        Ok(())
    }

    fn spec(&self) -> CacheSpec<'_> {
        CacheSpec {
            virtual_reservation: &self.virtual_reservation,
            residency: &self.residency,
            byte_length: self.byte_length,
            object_hash: &self.object_hash,
        }
    }

    pub(super) fn conflicts(&self, v: MemoryOperationRequest, r: MemoryOperationRequest) -> bool {
        self.residency.boot_generation == r.boot_generation
            && (self.residency.object == r.object
                || self.residency.mapping.id == r.mapping.id
                || [
                    self.virtual_reservation.operation_id,
                    self.residency.operation_id,
                ]
                .iter()
                .any(|id| [v.operation_id, r.operation_id].contains(id)))
    }
}

pub(super) struct OrdinaryOutput {
    pub(super) generation: u32,
    pub(super) creation: OrdinaryOutputCreation,
    pub(super) phase: Phase,
    cache: CacheObject,
}

impl<const SLOTS: usize> SealedObjects<SLOTS> {
    fn output(&self, id: OrdinaryOutputId) -> Result<&OrdinaryOutput, KernelStatus> {
        match self.slots.get(id.slot as usize) {
            Some(Slot::OrdinaryOutput(output)) if output.generation == id.generation => Ok(output),
            _ => Err(KernelStatus::StaleHandle),
        }
    }
    fn output_mut(&mut self, id: OrdinaryOutputId) -> Result<&mut OrdinaryOutput, KernelStatus> {
        match self.slots.get_mut(id.slot as usize) {
            Some(Slot::OrdinaryOutput(output)) if output.generation == id.generation => Ok(output),
            _ => Err(KernelStatus::StaleHandle),
        }
    }

    /// Exact replay and all namespace/capacity checks precede the original table mutation.
    /// The enclosing creator transaction must retain this cap-free ID until real closure.
    pub(in crate::objects) fn begin_output(
        &mut self,
        creation: OrdinaryOutputCreation,
    ) -> Result<OrdinaryOutputId, KernelStatus> {
        creation.validate()?;
        let mut vacant = None;
        for (index, slot) in self.slots.iter().enumerate() {
            match slot {
                Slot::OrdinaryOutput(held) => {
                    if held.creation == creation {
                        return if matches!(held.phase, Phase::Closing | Phase::PhysicallyClosed) {
                            Err(KernelStatus::AlreadyCompleted)
                        } else {
                            Ok(OrdinaryOutputId {
                                slot: index as u32,
                                generation: held.generation,
                            })
                        };
                    }
                    if held
                        .creation
                        .conflicts(creation.virtual_reservation, creation.residency)
                    {
                        return Err(KernelStatus::OperationDenied);
                    }
                }
                Slot::Occupied(held) => {
                    if creation
                        .conflicts(held.creation.virtual_reservation, held.creation.residency)
                    {
                        return Err(KernelStatus::OperationDenied);
                    }
                }
                Slot::Vacant { next_generation } if vacant.is_none() => {
                    vacant = Some((index, *next_generation))
                }
                _ => {}
            }
        }
        let (index, generation) = vacant.ok_or(KernelStatus::ResourceExhausted)?;
        self.slots[index] = Slot::OrdinaryOutput(OrdinaryOutput {
            generation,
            creation,
            phase: Phase::Building,
            cache: CacheObject::new(creation.byte_length),
        });
        Ok(OrdinaryOutputId {
            slot: index as u32,
            generation,
        })
    }

    pub(in crate::objects) fn output_creation(
        &self,
        id: OrdinaryOutputId,
    ) -> Result<OrdinaryOutputCreation, KernelStatus> {
        Ok(self.output(id)?.creation)
    }

    pub(in crate::objects) fn sealed_output_page(
        &self, id: OrdinaryOutputId, owner: OrdinaryInitialViewOwner, page_index: u64,
    ) -> Result<SealedOrdinaryOutputPage<'_>, KernelStatus> {
        let output = self.output(id)?;
        if output.creation.owner != owner { return Err(KernelStatus::StalePermit); }
        if output.phase != Phase::Sealed || page_index >= output.creation.byte_length / 4096 {
            return Err(KernelStatus::WrongState);
        }
        Ok(SealedOrdinaryOutputPage { id, creation: &output.creation, page_index })
    }

    pub(in crate::objects) fn released_output(
        &self, id: OrdinaryOutputId, owner: OrdinaryInitialViewOwner,
    ) -> Result<ReleasedOrdinaryOutput<'_>, KernelStatus> {
        let output = self.output(id)?;
        if output.creation.owner != owner { return Err(KernelStatus::StalePermit); }
        if output.phase != Phase::Closing || output.cache.cache_custody != BackingCustody::Released {
            return Err(KernelStatus::WrongState);
        }
        Ok(ReleasedOrdinaryOutput { id, creation: &output.creation })
    }

    pub(in crate::objects) fn release_output_cache<T: BootResidentExchangeTransport,
        const S: usize, const P: usize, const A: usize>(
        &mut self, id: OrdinaryOutputId, owner: OrdinaryInitialViewOwner,
        resident: &mut ResidentPageAuthority<P,A>, gateway: &mut BootResidentGatewayAdapter<T,S>,
    ) -> Result<(), WorkspaceMemoryExchangeFailure> {
        use WorkspaceMemoryExchangeFailure::NotSent;
        let output = self.output_mut(id).map_err(NotSent)?;
        if output.creation.owner != owner { return Err(NotSent(KernelStatus::StalePermit)); }
        if output.phase != Phase::Closing { return Err(NotSent(KernelStatus::WrongState)); }
        resident.return_unattached_output_cache(id, output.creation).map_err(NotSent)?;
        output.cache.close(&mut output.phase, output.creation.spec(), resident, gateway, false)
    }

    pub(in crate::objects) fn close_output_one<T: BootResidentExchangeTransport,
        const S: usize, const P: usize, const A: usize>(
        &mut self, id: OrdinaryOutputId, owner: OrdinaryInitialViewOwner,
        resident: &mut ResidentPageAuthority<P,A>, gateway: &mut BootResidentGatewayAdapter<T,S>,
        release_only: bool,
    ) -> Result<bool, WorkspaceMemoryExchangeFailure> {
        use WorkspaceMemoryExchangeFailure::NotSent;
        let output = self.output_mut(id).map_err(NotSent)?;
        if output.creation.owner != owner { return Err(NotSent(KernelStatus::StalePermit)); }
        if !matches!(output.phase, Phase::Closing | Phase::PhysicallyClosed) {
            output.phase = Phase::Closing;
            return Ok(true);
        }
        if resident.return_unattached_output_cache(id, output.creation).map_err(NotSent)? {
            return Ok(true);
        }
        output.cache.close_one(&mut output.phase, output.creation.spec(), resident, gateway, !release_only)
    }

    pub(in crate::objects) fn output_physically_closed(
        &self, id: OrdinaryOutputId, owner: OrdinaryInitialViewOwner,
    ) -> Result<bool, KernelStatus> {
        let output = self.output(id)?;
        if output.creation.owner != owner { return Err(KernelStatus::StalePermit); }
        Ok(output.phase == Phase::PhysicallyClosed)
    }

    pub(in crate::objects) fn output_prepare_may_be_absent(
        &self, id: OrdinaryOutputId,
    ) -> Result<bool, KernelStatus> {
        let output = self.output(id)?;
        let unsettled = |custody| custody == BackingCustody::Prepare
            || (custody == BackingCustody::Unsent
                && !matches!(output.phase, Phase::Closing | Phase::PhysicallyClosed));
        Ok(unsettled(output.cache.virtual_custody) || unsettled(output.cache.cache_custody))
    }

    /// Closing revokes future output use. Currently this only supports the original cache
    /// states with no install/AS attachment. Live output detach requires the later D130 bridge;
    /// this method must not stand in for that bridge or for generic scrub.
    pub(in crate::objects) fn close_output(
        &mut self,
        id: OrdinaryOutputId,
        owner: OrdinaryInitialViewOwner,
    ) -> Result<(), KernelStatus> {
        let output = self.output_mut(id)?;
        if output.creation.owner != owner {
            return Err(KernelStatus::StalePermit);
        }
        if output.phase != Phase::PhysicallyClosed {
            output.phase = Phase::Closing;
        }
        Ok(())
    }

    pub(in crate::objects) fn preflight_output_closing(
        &self, id: OrdinaryOutputId, owner: OrdinaryInitialViewOwner,
    ) -> Result<(), KernelStatus> {
        let output = self.output(id)?;
        if output.creation.owner != owner { return Err(KernelStatus::StalePermit); }
        if !matches!(output.phase, Phase::Closing | Phase::PhysicallyClosed) {
            return Err(KernelStatus::WrongState);
        }
        Ok(())
    }

    pub(in crate::objects) fn drive_output<
        T: BootResidentExchangeTransport,
        const S: usize,
        const P: usize,
        const A: usize,
    >(
        &mut self,
        id: OrdinaryOutputId,
        owner: OrdinaryInitialViewOwner,
        action: GatewayAction<'_>,
        resident: &mut ResidentPageAuthority<P, A>,
        gateway: &mut BootResidentGatewayAdapter<T, S>,
    ) -> Result<(), WorkspaceMemoryExchangeFailure> {
        use WorkspaceMemoryExchangeFailure::NotSent;
        let sealing = matches!(&action, GatewayAction::Seal);
        let output = self.output_mut(id).map_err(NotSent)?;
        if output.creation.owner != owner {
            return Err(NotSent(KernelStatus::StalePermit));
        }
        if matches!(&action, GatewayAction::Close) {
            if !matches!(output.phase, Phase::Closing | Phase::PhysicallyClosed) {
                return Err(NotSent(KernelStatus::WrongState));
            }
            resident.return_unattached_output_cache(id, output.creation).map_err(NotSent)?;
        }
        output.cache.drive(
            &mut output.phase,
            output.creation.spec(),
            action,
            resident,
            gateway,
        )?;
        if sealing {
            output
                .cache
                .finish_seal(&mut output.phase, output.creation.spec(), resident)
                .map_err(NotSent)?;
        }
        Ok(())
    }

    pub(in crate::objects) fn seal_output_with<
        T: BootResidentExchangeTransport, const S: usize, const P: usize, const A: usize,
        F: FnMut() -> Result<(), KernelStatus>,
    >(
        &mut self, id: OrdinaryOutputId, owner: OrdinaryInitialViewOwner,
        resident: &mut ResidentPageAuthority<P, A>, gateway: &mut BootResidentGatewayAdapter<T, S>,
        recheck: F,
    ) -> Result<(), WorkspaceMemoryExchangeFailure> {
        use WorkspaceMemoryExchangeFailure::NotSent;
        let output = self.output_mut(id).map_err(NotSent)?;
        if output.creation.owner != owner { return Err(NotSent(KernelStatus::StalePermit)); }
        output.cache.drive_seal_with(&mut output.phase, output.creation.spec(), resident, gateway, recheck)?;
        output.cache.finish_seal(&mut output.phase, output.creation.spec(), resident).map_err(NotSent)
    }

    /// Run one original Provision effect, invoking the caller's creator/namespace gate
    /// immediately before and after each HS exchange. Returns true only when the original
    /// cache operation and every resident page are committed and bound.
    pub(in crate::objects) fn drive_output_provision_one_with<
        T: BootResidentExchangeTransport,
        const S: usize,
        const P: usize,
        const A: usize,
        F: FnMut() -> Result<(), KernelStatus>,
    >(
        &mut self,
        id: OrdinaryOutputId,
        owner: OrdinaryInitialViewOwner,
        resident: &mut ResidentPageAuthority<P, A>,
        gateway: &mut BootResidentGatewayAdapter<T, S>,
        recheck: F,
    ) -> Result<bool, WorkspaceMemoryExchangeFailure> {
        use WorkspaceMemoryExchangeFailure::NotSent;
        let output = self.output_mut(id).map_err(NotSent)?;
        if output.creation.owner != owner {
            return Err(NotSent(KernelStatus::StalePermit));
        }
        output.cache.drive_output_provision_one_with(
            &mut output.phase,
            output.creation.spec(),
            resident,
            gateway,
            recheck,
        )
    }

    pub(in crate::objects) fn retire_output(
        &mut self,
        id: OrdinaryOutputId,
        owner: OrdinaryInitialViewOwner,
    ) -> Result<(), KernelStatus> {
        let output = self.output(id)?;
        if output.creation.owner != owner {
            return Err(KernelStatus::StalePermit);
        }
        if output.phase != Phase::PhysicallyClosed {
            return Err(KernelStatus::WrongState);
        }
        self.slots[id.slot as usize] = match id.generation.checked_add(1) {
            Some(next_generation)
                if u64::from(next_generation) <= shared::kernel_abi::RawHandle::GENERATION_MASK =>
            {
                Slot::Vacant { next_generation }
            }
            _ => Slot::Retired,
        };
        Ok(())
    }
}
