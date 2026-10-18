//! The original sealed-cache backing state, shared by typed owners in the same table.
//! Identity/publication and reference authority stay with each original owner.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct CacheSpec<'a> {
    pub(super) virtual_reservation: &'a MemoryOperationRequest,
    pub(super) residency: &'a MemoryOperationRequest,
    pub(super) byte_length: u64,
    pub(super) object_hash: &'a [u8; 32],
}
impl CacheSpec<'_> {
    pub(super) fn page_count(self) -> u64 {
        self.byte_length.div_ceil(4096)
    }
    pub(super) fn page_bytes(self, page: u64) -> Result<usize, KernelStatus> {
        if page >= self.page_count() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(core::cmp::min(4096, self.byte_length - page * 4096) as usize)
    }
}

pub(super) struct CacheObject {
    pub(super) object_hash: blake3::Hasher,
    pub(super) hashed_pages: u64,
    pub(super) virtual_custody: BackingCustody,
    pub(super) cache_custody: BackingCustody,
    pub(super) cache_reserved: bool,
}
impl CacheObject {
    pub(super) fn new(byte_length: u64) -> Self {
        let mut object_hash = blake3::Hasher::new();
        object_hash.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
        object_hash.update(&byte_length.to_le_bytes());
        Self {
            object_hash,
            hashed_pages: 0,
            virtual_custody: BackingCustody::Unsent,
            cache_custody: BackingCustody::Unsent,
            cache_reserved: false,
        }
    }
    pub(super) fn hash_page(
        &mut self,
        phase: Phase,
        spec: CacheSpec<'_>,
        intent: &PreparedCacheWritePage,
        bytes: &[u8],
    ) -> Result<(), KernelStatus> {
        let page_index = intent.reserved().page_index();
        if phase != Phase::Building
            || intent.reserved().request() != *spec.residency
            || bytes.len() != spec.page_bytes(page_index)?
            || intent.bytes() != bytes.len() as u64
            || intent.digest() != shared::workspace_memory_gateway::cache_page_write_digest(bytes)
            || page_index > self.hashed_pages
        {
            return Err(KernelStatus::OperationDenied);
        }
        if page_index == self.hashed_pages {
            self.object_hash.update(bytes);
            self.hashed_pages += 1;
        }
        // Earlier pages can replay only through the original immutable resident intent.
        Ok(())
    }
    pub(super) fn prepare_seal<const P: usize, const A: usize>(
        &mut self,
        phase: &mut Phase,
        spec: CacheSpec<'_>,
        resident: &ResidentPageAuthority<P, A>,
    ) -> Result<(), KernelStatus> {
        if !matches!(*phase, Phase::Building | Phase::Sealing | Phase::Sealed) {
            return Err(KernelStatus::WrongState);
        }
        if self.hashed_pages != spec.page_count()
            || self.object_hash.finalize().as_bytes() != spec.object_hash
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        resident.validate_cache_contents(*spec.residency, spec.byte_length)?;
        if *phase == Phase::Building {
            *phase = Phase::Sealing;
        }
        Ok(())
    }
    pub(super) fn finish_seal<const P: usize, const A: usize>(
        &mut self,
        phase: &mut Phase,
        spec: CacheSpec<'_>,
        resident: &ResidentPageAuthority<P, A>,
    ) -> Result<(), KernelStatus> {
        self.prepare_seal(phase, spec, resident)?;
        if *phase == Phase::Sealed {
            return Err(KernelStatus::AlreadyCompleted);
        }
        for page in 0..spec.page_count() {
            if resident.cache_backing(*spec.residency, page)?.2 != MemoryOperationState::Sealed {
                return Err(KernelStatus::WouldBlock);
            }
        }
        *phase = Phase::Sealed;
        Ok(())
    }
    pub(super) fn drive<
        T: BootResidentExchangeTransport,
        const S: usize,
        const P: usize,
        const A: usize,
    >(
        &mut self,
        phase: &mut Phase,
        spec: CacheSpec<'_>,
        action: GatewayAction<'_>,
        resident: &mut ResidentPageAuthority<P, A>,
        gateway: &mut BootResidentGatewayAdapter<T, S>,
    ) -> Result<(), WorkspaceMemoryExchangeFailure> {
        use WorkspaceMemoryExchangeFailure::NotSent;
        match action {
            GatewayAction::Provision => {
                if *phase != Phase::Building {
                    return Err(NotSent(KernelStatus::WrongState));
                }
                // Reserve the full original local arena before the first physical charge.
                if !self.cache_reserved {
                    resident
                        .reserve_cache_pages(*spec.residency)
                        .map_err(NotSent)?;
                    self.cache_reserved = true;
                }
                if let Err(error) = provision_backing(
                    &mut self.virtual_custody,
                    *spec.virtual_reservation,
                    gateway,
                ) {
                    if self.virtual_custody == BackingCustody::Absent {
                        *phase = Phase::Closing;
                    }
                    return Err(error);
                }
                if let Err(error) =
                    provision_backing(&mut self.cache_custody, *spec.residency, gateway)
                {
                    if self.cache_custody == BackingCustody::Absent {
                        *phase = Phase::Closing;
                    }
                    return Err(error);
                }
                for page in 0..spec.page_count() {
                    match resident.cache_backing(*spec.residency, page) {
                        Ok((_, _, MemoryOperationState::Committed)) => continue,
                        Err(KernelStatus::WouldBlock) => {}
                        Ok(_) => return Err(NotSent(KernelStatus::WrongState)),
                        Err(error) => return Err(NotSent(error)),
                    }
                    let reserved = resident
                        .reserved_cache_page(*spec.residency, page)
                        .map_err(NotSent)?;
                    let receipt = gateway.materialize_cache_page(reserved)?;
                    resident
                        .bind_cache_backing(receipt)
                        .map_err(|_| WorkspaceMemoryExchangeFailure::Uncertain)?;
                }
                Ok(())
            }
            GatewayAction::Write { page_index, bytes } => {
                // This preflight precedes the resident write-intent mutation. Hash state and
                // resident intent cannot advance on an out-of-order or wrong-size page.
                if *phase != Phase::Building
                    || self.virtual_custody != BackingCustody::Committed
                    || self.cache_custody != BackingCustody::Committed
                    || page_index > self.hashed_pages
                    || bytes.len() != spec.page_bytes(page_index).map_err(NotSent)?
                {
                    return Err(NotSent(KernelStatus::OperationDenied));
                }
                let request = *spec.residency;
                let write = resident
                    .prepare_cache_write_page(request, page_index, bytes)
                    .map_err(NotSent)?;
                self.hash_page(*phase, spec, &write, bytes)
                    .map_err(NotSent)?;
                let receipt = gateway.write_cache_page(write, bytes)?;
                resident
                    .consume_cache_write(receipt)
                    .map_err(|_| WorkspaceMemoryExchangeFailure::Uncertain)?;
                Ok(())
            }
            GatewayAction::Seal => {
                self.drive_seal_with(phase, spec, resident, gateway, || Ok(()))
            }
            GatewayAction::Close => self.close(phase, spec, resident, gateway, true),
        }
    }

    pub(super) fn drive_seal_with<
        T: BootResidentExchangeTransport, const S: usize, const P: usize, const A: usize,
        F: FnMut() -> Result<(), KernelStatus>,
    >(
        &mut self, phase: &mut Phase, spec: CacheSpec<'_>,
        resident: &mut ResidentPageAuthority<P, A>,
        gateway: &mut BootResidentGatewayAdapter<T, S>, mut recheck: F,
    ) -> Result<(), WorkspaceMemoryExchangeFailure> {
        use WorkspaceMemoryExchangeFailure::NotSent;
        if *phase == Phase::Sealed { return Err(NotSent(KernelStatus::AlreadyCompleted)); }
        self.prepare_seal(phase, spec, resident).map_err(NotSent)?;
        let reserved = resident.reserved_cache_operation(*spec.residency).map_err(NotSent)?;
        recheck().map_err(NotSent)?;
        let result = gateway.exchange_cache_operation(WorkspaceMemoryAction::Seal, reserved);
        let current = recheck();
        let receipt = result?;
        current.map_err(|_| WorkspaceMemoryExchangeFailure::Uncertain)?;
        resident.consume_cache_seal(receipt).map_err(|_| WorkspaceMemoryExchangeFailure::Uncertain)?;
        Ok(())
    }

    /// Advance an OrdinaryOutput's Provision by at most one HS effect. The caller's
    /// recheck runs immediately before and after that effect. Intent is kept in the
    /// original custody/reservation fields, so a lost reply replays the same request.
    pub(super) fn drive_output_provision_one_with<
        T: BootResidentExchangeTransport,
        const S: usize,
        const P: usize,
        const A: usize,
        F: FnMut() -> Result<(), KernelStatus>,
    >(
        &mut self,
        phase: &mut Phase,
        spec: CacheSpec<'_>,
        resident: &mut ResidentPageAuthority<P, A>,
        gateway: &mut BootResidentGatewayAdapter<T, S>,
        mut recheck: F,
    ) -> Result<bool, WorkspaceMemoryExchangeFailure> {
        use WorkspaceMemoryExchangeFailure::{NotSent, Rejected, Uncertain};
        if *phase != Phase::Building {
            return Err(NotSent(KernelStatus::WrongState));
        }

        // The arena reservation is local and idempotent. Reserve the complete exact
        // page range before any HS charge, as the Source Provision path does.
        if !self.cache_reserved {
            resident
                .reserve_cache_pages(*spec.residency)
                .map_err(NotSent)?;
            self.cache_reserved = true;
            return Ok(false);
        }

        // Provision each original backing through its persisted custody. Never perform
        // Prepare and Commit in one call: production can re-authenticate between them.
        for (custody, request) in [
            (&mut self.virtual_custody, *spec.virtual_reservation),
            (&mut self.cache_custody, *spec.residency),
        ] {
            if *custody == BackingCustody::Committed {
                continue;
            }
            let (action, first_prepare, prior) = match *custody {
                BackingCustody::Unsent => {
                    *custody = BackingCustody::Prepare;
                    (WorkspaceMemoryAction::Prepare, true, BackingCustody::Unsent)
                }
                BackingCustody::Prepare => (
                    WorkspaceMemoryAction::Prepare,
                    false,
                    BackingCustody::Prepare,
                ),
                BackingCustody::Prepared => {
                    *custody = BackingCustody::Commit;
                    (
                        WorkspaceMemoryAction::Commit,
                        false,
                        BackingCustody::Prepared,
                    )
                }
                BackingCustody::Commit => {
                    (WorkspaceMemoryAction::Commit, false, BackingCustody::Commit)
                }
                BackingCustody::Absent => {
                    *phase = Phase::Closing;
                    return Err(NotSent(KernelStatus::WrongState));
                }
                _ => return Err(NotSent(KernelStatus::WrongState)),
            };

            if let Err(status) = recheck() {
                *custody = prior;
                return Err(NotSent(status));
            }
            let result = gateway.exchange_workspace_memory(action, request);
            let after = recheck();
            match result {
                Err(NotSent(status)) => {
                    // A definite non-send restores only the intent created for this
                    // attempt; previously uncertain Prepare/Commit remains exact.
                    *custody = prior;
                    let _ = after;
                    return Err(NotSent(status));
                }
                Err(Rejected(status)) => {
                    if after.is_err() {
                        return Err(Uncertain);
                    }
                    if action == WorkspaceMemoryAction::Prepare
                        && crate::boot_resident_gateway::prepare_rejection_proves_absence(
                            !first_prepare,
                            status,
                        )
                    {
                        *custody = BackingCustody::Absent;
                        *phase = Phase::Closing;
                    }
                    return Err(Rejected(status));
                }
                Err(Uncertain) => return Err(Uncertain),
                Ok(state) => {
                    if after.is_err() {
                        return Err(Uncertain);
                    }
                    *custody = match (action, state) {
                        (WorkspaceMemoryAction::Prepare, MemoryOperationState::Prepared) => {
                            BackingCustody::Prepared
                        }
                        (WorkspaceMemoryAction::Prepare, MemoryOperationState::Committed) => {
                            BackingCustody::Committed
                        }
                        (WorkspaceMemoryAction::Commit, MemoryOperationState::Committed) => {
                            BackingCustody::Committed
                        }
                        _ => return Err(Uncertain),
                    };
                    return Ok(false);
                }
            }
        }

        // All backing operations are committed. Materialize at most one page per call;
        // a lost/post-gate reply leaves the original reserved page unbound for exact replay.
        for page in 0..spec.page_count() {
            match resident.cache_backing(*spec.residency, page) {
                Ok((_, _, MemoryOperationState::Committed)) => continue,
                Err(KernelStatus::WouldBlock) => {}
                Ok(_) => return Err(NotSent(KernelStatus::WrongState)),
                Err(error) => return Err(NotSent(error)),
            }
            let reserved = resident
                .reserved_cache_page(*spec.residency, page)
                .map_err(NotSent)?;
            recheck().map_err(NotSent)?;
            let receipt = gateway.materialize_cache_page(reserved);
            let after = recheck();
            match receipt {
                Ok(receipt) => {
                    if after.is_err() {
                        return Err(Uncertain);
                    }
                    resident
                        .bind_cache_backing(receipt)
                        .map_err(|_| Uncertain)?;
                    return Ok(false);
                }
                Err(NotSent(status)) => {
                    let _ = after;
                    return Err(NotSent(status));
                }
                Err(Rejected(status)) => {
                    if after.is_err() {
                        return Err(Uncertain);
                    }
                    return Err(Rejected(status));
                }
                Err(Uncertain) => return Err(Uncertain),
            }
        }
        Ok(true)
    }
    /// A typed output may stop after the real cache terminal while D130 consumes
    /// detached facts. Only the complete mode can ACK, close virtual and retire.
    /// Confirm at most one existing custody transition or one local close action.
    /// Unknown exchanges retain the exact original intent and report no confirmed step.
    pub(super) fn close_one<
        T: BootResidentExchangeTransport, const S: usize, const P: usize, const A: usize,
    >(
        &mut self, phase: &mut Phase, spec: CacheSpec<'_>,
        resident: &mut ResidentPageAuthority<P, A>,
        gateway: &mut BootResidentGatewayAdapter<T, S>, acknowledge: bool,
    ) -> Result<bool, WorkspaceMemoryExchangeFailure> {
        use WorkspaceMemoryExchangeFailure::{NotSent, Uncertain};
        if *phase == Phase::PhysicallyClosed { return Ok(false); }
        if *phase != Phase::Closing { return Err(NotSent(KernelStatus::WrongState)); }
        if matches!(self.cache_custody, BackingCustody::Prepare | BackingCustody::Commit) {
            let result = resolve_prepare_or_commit(&mut self.cache_custody, *spec.residency, gateway);
            if self.cache_custody != BackingCustody::Absent { result?; }
            return Ok(true);
        }
        if matches!(self.cache_custody, BackingCustody::Unsent | BackingCustody::Absent) {
            if self.cache_reserved {
                resident.cancel_absent_cache_reservation(*spec.residency).map_err(NotSent)?;
                self.cache_reserved = false;
                return Ok(true);
            }
        } else if !(self.cache_custody == BackingCustody::Acknowledged
            || (!acknowledge && matches!(self.cache_custody,
                BackingCustody::Aborted | BackingCustody::Released | BackingCustody::Acknowledge)))
        {
            // ACK preflight is effect-free and must precede the persisted ACK intent.
            if matches!(self.cache_custody,
                BackingCustody::Aborted | BackingCustody::Released | BackingCustody::Acknowledge)
            { resident.preflight_cache_acknowledge(*spec.residency).map_err(NotSent)?; }
            prepare_close(&mut self.cache_custody);
            prepare_ack(&mut self.cache_custody);
            let (action, expected, next) = close_action(self.cache_custody)
                .ok_or(NotSent(KernelStatus::WrongState))?;
            let reserved = resident.reserved_cache_operation(*spec.residency).map_err(NotSent)?;
            let receipt = gateway.exchange_cache_operation(action, reserved)?;
            if receipt.state() != expected { return Err(Uncertain); }
            resident.consume_cache_closure(receipt).map_err(|_| Uncertain)?;
            self.cache_custody = next;
            if next == BackingCustody::Acknowledged { self.cache_reserved = false; }
            return Ok(true);
        }
        if !acknowledge { return Ok(false); }
        if matches!(self.virtual_custody, BackingCustody::Prepare | BackingCustody::Commit) {
            let result = resolve_prepare_or_commit(&mut self.virtual_custody, *spec.virtual_reservation, gateway);
            if self.virtual_custody != BackingCustody::Absent { result?; }
            return Ok(true);
        }
        if !matches!(self.virtual_custody,
            BackingCustody::Unsent | BackingCustody::Absent | BackingCustody::Acknowledged)
        {
            prepare_close(&mut self.virtual_custody);
            prepare_ack(&mut self.virtual_custody);
            let (action, expected, next) = close_action(self.virtual_custody)
                .ok_or(NotSent(KernelStatus::WrongState))?;
            if gateway.exchange_workspace_memory(action, *spec.virtual_reservation)? != expected {
                return Err(Uncertain);
            }
            self.virtual_custody = next;
            return Ok(true);
        }
        // The owner's retirement is the local unit after both original ACK/absence proofs.
        *phase = Phase::PhysicallyClosed;
        Ok(true)
    }

    pub(super) fn close<
        T: BootResidentExchangeTransport, const S: usize, const P: usize, const A: usize,
    >(
        &mut self, phase: &mut Phase, spec: CacheSpec<'_>,
        resident: &mut ResidentPageAuthority<P, A>,
        gateway: &mut BootResidentGatewayAdapter<T, S>, acknowledge: bool,
    ) -> Result<(), WorkspaceMemoryExchangeFailure> {
        // Synchronous callers share the same body. Each custody chain has at most one
        // unresolved Prepare/Commit, one terminal and one ACK, followed by local retirement.
        for _ in 0..8 {
            if !self.close_one(phase, spec, resident, gateway, acknowledge)? { return Ok(()); }
        }
        debug_assert!(*phase == Phase::PhysicallyClosed || !acknowledge);
        Ok(())
    }
}
