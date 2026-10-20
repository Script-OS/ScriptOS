//! Complete historical completion observations. These data never authorize reclaim or ACK.
//! Kernel facts are projected one way; decoding cannot recreate a kernel proof or live VM handle.
use crate::kernel_abi::{
    HandleType, KernelStatus, ProcessCompletionAckOutcome, ReceivedSubjectKind,
};
use crate::raw_store_service::RawStoreRefObservation;

pub const COMPLETION_RECORD_BYTES: usize = 1280;
pub const COMPLETION_RECORD_REVISION: u32 = 1;
pub const COMPLETION_ATTACHMENT_SLOTS: usize = 32;
pub const COMPLETION_HISTORY_BYTES: usize = 1392;
pub const COMPLETION_HISTORY_REVISION: u32 = 1;
pub const COMPLETION_HISTORY_HEADER_BYTES: usize = 112;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompletionObjectIdentity {
    pub kind: HandleType,
    pub slot: u32,
    pub generation: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompletionExitIdentity {
    pub process: CompletionObjectIdentity,
    pub exit: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompletionContext {
    pub subject_kind: ReceivedSubjectKind,
    /// UserId, BootRoot role, or System PackageInstanceId.
    pub subject_id: u64,
    /// Zero for User; BootGenerationId for BootRoot; AssemblyRevision for System.
    pub subject_generation: u64,
    pub workspace: u64,
    pub workspace_generation: u32,
    pub package_instance: u64,
    pub process: CompletionObjectIdentity,
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompletionCause {
    ExitDeclared = 1,
    StartFailed = 2,
    InitializationFailed = 3,
    Fault = 4,
    Killed = 5,
}
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompletionActor {
    ProcessSelf = 1,
    Kernel = 2,
    AuthorizedController = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompletionTermination {
    pub identity: CompletionExitIdentity,
    pub cause: CompletionCause,
    pub actor: CompletionActor,
    pub status: u64,
    pub lifecycle_epoch: u64,
    pub address_space: Option<(u32, u32)>,
    pub context: Option<CompletionContext>,
    pub attachment_count: u8,
    pub attachments: [Option<CompletionObjectIdentity>; COMPLETION_ATTACHMENT_SLOTS],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompletionFinalized {
    pub identity: CompletionExitIdentity,
    pub threads_released: u8,
    pub handles_closed: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompletionHandleClosure {
    pub identity: CompletionExitIdentity,
    pub pre_close_snapshot: [u8; 32],
    pub post_close_snapshot: [u8; 32],
    pub closed_handle_count: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompletionAddressSpaceOutcome {
    Reclaimed { next_generation: u32 },
    Retired,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompletionAddressSpaceDetails {
    Published {
        historic_owner: (u32, u32),
        pending_count: u32,
        thread_set_digest: [u8; 32],
        current_view_count: u32,
        current_view_digest: [u8; 32],
        release_digest: [u8; 32],
    },
    UnpublishedRollback {
        boot_generation: u64,
        root_index: u32,
        role: u64,
        lease_digest: [u8; 32],
        lease_count: u32,
        fault_closure_digest: [u8; 32],
        released_borrow_count: u32,
    },
    OrdinaryUnpublishedRollback {
        permit: CompletionObjectIdentity,
        authority: CompletionObjectIdentity,
        launch: u64,
        lease_digest: [u8; 32],
        lease_count: u32,
        fault_closure_digest: [u8; 32],
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompletionAddressSpaceClosure {
    pub identity: CompletionExitIdentity,
    pub lifecycle_epoch: u64,
    pub address_space: (u32, u32),
    pub previous_generation: u32,
    pub outcome: CompletionAddressSpaceOutcome,
    pub asid: u16,
    /// Historical pool identity, never a live VM handle.
    pub root_index: u16,
    pub root_generation: u32,
    pub root_gpa: u64,
    pub target_harts: u64,
    pub closure_digest: [u8; 32],
    pub initial_layout_seal_digest: [u8; 32],
    pub page_set_digest: [u8; 32],
    pub disposition_digest: [u8; 32],
    pub vm_leaf_digest: [u8; 32],
    pub resident_detach_digest: [u8; 32],
    pub scrubbed_digest: [u8; 32],
    pub leaf_count: u32,
    pub unique_page_count: u32,
    pub scrub_page_count: u32,
    pub retained_page_count: u32,
    pub remaining_attachment_count: u32,
    pub remaining_owner_count: u32,
    pub details: CompletionAddressSpaceDetails,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompletionDeviceClosure {
    pub identity: CompletionExitIdentity,
    pub device_count: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompletionRecordObservation {
    pub identity: CompletionExitIdentity,
    pub termination: CompletionTermination,
    pub finalized: CompletionFinalized,
    pub handle_table_closure: CompletionHandleClosure,
    pub address_space_closure: CompletionAddressSpaceClosure,
    pub ipc_closure: Option<CompletionExitIdentity>,
    pub device_closure: Option<CompletionDeviceClosure>,
}

fn require(ok: bool) -> Result<(), KernelStatus> {
    if ok {
        Ok(())
    } else {
        Err(KernelStatus::InvalidDescriptor)
    }
}
impl CompletionObjectIdentity {
    fn validate(self) -> Result<(), KernelStatus> {
        require(self.generation != 0)
    }
}
impl CompletionExitIdentity {
    fn validate(self) -> Result<(), KernelStatus> {
        self.process.validate()?;
        require(self.process.kind == HandleType::Process && self.exit != 0)
    }
}
impl CompletionRecordObservation {
    /// Validate representation and identity consistency, never the truth of kernel facts.
    pub fn validate(&self) -> Result<(), KernelStatus> {
        self.identity.validate()?;
        let t = &self.termination;
        let a = &self.address_space_closure;
        require(
            t.identity == self.identity
                && self.finalized.identity == self.identity
                && self.handle_table_closure.identity == self.identity
                && a.identity == self.identity
                && t.lifecycle_epoch != 0
                && a.lifecycle_epoch != 0
                && a.address_space.1 != 0
                && a.previous_generation != 0
                && a.root_generation != 0,
        )?;
        if let Some((_, generation)) = t.address_space {
            require(generation != 0)?;
        }
        if let Some(c) = t.context {
            c.process.validate()?;
            require(
                c.process == self.identity.process
                    && c.subject_id != 0
                    && c.workspace != 0
                    && c.workspace_generation != 0
                    && c.package_instance != 0,
            )?;
            require(match c.subject_kind {
                ReceivedSubjectKind::User => c.subject_generation == 0,
                ReceivedSubjectKind::BootRoot => c.subject_generation != 0,
                ReceivedSubjectKind::System => {
                    c.subject_generation != 0 && c.subject_id == c.package_instance
                }
            })?;
        }
        require(usize::from(t.attachment_count) == t.attachments.iter().flatten().count())?;
        for object in t.attachments.iter().flatten() {
            object.validate()?;
        }
        if let CompletionAddressSpaceOutcome::Reclaimed { next_generation } = a.outcome {
            require(next_generation != 0)?;
        }
        match a.details {
            CompletionAddressSpaceDetails::Published { historic_owner, .. } => {
                require(historic_owner.1 != 0)?
            }
            CompletionAddressSpaceDetails::UnpublishedRollback {
                boot_generation,
                role,
                ..
            } => require(boot_generation != 0 && role != 0)?,
            CompletionAddressSpaceDetails::OrdinaryUnpublishedRollback {
                permit,
                authority,
                launch,
                ..
            } => {
                permit.validate()?;
                authority.validate()?;
                require(
                    permit.kind == HandleType::StartPermit
                        && authority.kind == HandleType::LaunchAuthority
                        && launch != 0,
                )?;
            }
        }
        if let Some(ipc) = self.ipc_closure {
            require(ipc == self.identity)?;
        }
        if let Some(device) = self.device_closure {
            require(device.identity == self.identity)?;
        }
        Ok(())
    }

    /// Complete validation precedes writing, so an invalid input leaves output untouched.
    pub fn encode_into(
        &self,
        output: &mut [u8; COMPLETION_RECORD_BYTES],
    ) -> Result<(), KernelStatus> {
        self.validate()?;
        output.fill(0);
        let mut w = Writer {
            bytes: output,
            at: 0,
        };
        w.bytes(b"SOSCOMP1");
        w.u32(COMPLETION_RECORD_REVISION);
        w.u32(COMPLETION_RECORD_BYTES as u32);
        w.identity(self.identity);
        let t = &self.termination;
        w.identity(t.identity);
        w.u32(t.cause as u32);
        w.u32(t.actor as u32);
        w.u64(t.status);
        w.u64(t.lifecycle_epoch);
        w.u32(u32::from(t.address_space.is_some()));
        if let Some(space) = t.address_space {
            w.pair(space);
        } else {
            w.zero(8);
        }
        w.u32(u32::from(t.context.is_some()));
        if let Some(c) = t.context {
            w.u32(c.subject_kind as u32);
            w.u64(c.subject_id);
            w.u64(c.subject_generation);
            w.u64(c.workspace);
            w.u32(c.workspace_generation);
            w.u64(c.package_instance);
            w.object(c.process);
        } else {
            w.zero(52);
        }
        w.u32(u32::from(t.attachment_count));
        for object in t.attachments {
            w.u32(u32::from(object.is_some()));
            if let Some(object) = object {
                w.object(object);
            } else {
                w.zero(12);
            }
        }
        w.identity(self.finalized.identity);
        w.u32(u32::from(self.finalized.threads_released));
        w.u64(self.finalized.handles_closed);
        let h = &self.handle_table_closure;
        w.identity(h.identity);
        w.bytes(&h.pre_close_snapshot);
        w.bytes(&h.post_close_snapshot);
        w.u32(h.closed_handle_count);
        let a = &self.address_space_closure;
        w.u32(match a.details {
            CompletionAddressSpaceDetails::Published { .. } => 1,
            CompletionAddressSpaceDetails::UnpublishedRollback { .. } => 2,
            CompletionAddressSpaceDetails::OrdinaryUnpublishedRollback { .. } => 3,
        });
        match a.outcome {
            CompletionAddressSpaceOutcome::Reclaimed { next_generation } => {
                w.u32(1);
                w.u32(next_generation);
            }
            CompletionAddressSpaceOutcome::Retired => {
                w.u32(2);
                w.u32(0);
            }
        }
        w.bytes(&a.closure_digest);
        w.identity(a.identity);
        w.u64(a.lifecycle_epoch);
        w.pair(a.address_space);
        w.u32(a.previous_generation);
        w.u16(a.asid);
        w.u16(a.root_index);
        w.u32(a.root_generation);
        w.u64(a.root_gpa);
        w.u64(a.target_harts);
        for digest in [
            &a.initial_layout_seal_digest,
            &a.page_set_digest,
            &a.disposition_digest,
            &a.vm_leaf_digest,
            &a.resident_detach_digest,
            &a.scrubbed_digest,
        ] {
            w.bytes(digest);
        }
        for count in [
            a.leaf_count,
            a.unique_page_count,
            a.scrub_page_count,
            a.retained_page_count,
            a.remaining_attachment_count,
            a.remaining_owner_count,
        ] {
            w.u32(count);
        }
        match a.details {
            CompletionAddressSpaceDetails::Published {
                historic_owner,
                pending_count,
                thread_set_digest,
                current_view_count,
                current_view_digest,
                release_digest,
            } => {
                w.pair(historic_owner);
                w.u32(pending_count);
                w.bytes(&thread_set_digest);
                w.u32(current_view_count);
                w.bytes(&current_view_digest);
                w.bytes(&release_digest);
            }
            CompletionAddressSpaceDetails::UnpublishedRollback {
                boot_generation,
                root_index,
                role,
                lease_digest,
                lease_count,
                fault_closure_digest,
                released_borrow_count,
            } => {
                w.u64(boot_generation);
                w.u32(root_index);
                w.u64(role);
                w.bytes(&lease_digest);
                w.u32(lease_count);
                w.bytes(&fault_closure_digest);
                w.u32(released_borrow_count);
                w.zero(20);
            }
            CompletionAddressSpaceDetails::OrdinaryUnpublishedRollback {
                permit,
                authority,
                launch,
                lease_digest,
                lease_count,
                fault_closure_digest,
            } => {
                w.object(permit);
                w.object(authority);
                w.u64(launch);
                w.bytes(&lease_digest);
                w.u32(lease_count);
                w.bytes(&fault_closure_digest);
                w.zero(12);
            }
        }
        w.u32(u32::from(self.ipc_closure.is_some()));
        if let Some(ipc) = self.ipc_closure {
            w.identity(ipc);
        } else {
            w.zero(20);
        }
        w.u32(u32::from(self.device_closure.is_some()));
        if let Some(d) = self.device_closure {
            w.identity(d.identity);
            w.u32(d.device_count);
        } else {
            w.zero(24);
        }
        w.zero(8);
        debug_assert_eq!(w.at, COMPLETION_RECORD_BYTES);
        Ok(())
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, KernelStatus> {
        require(bytes.len() == COMPLETION_RECORD_BYTES)?;
        let mut r = Reader { bytes, at: 0 };
        require(r.array::<8>() == *b"SOSCOMP1")?;
        require(
            r.u32() == COMPLETION_RECORD_REVISION && r.u32() == COMPLETION_RECORD_BYTES as u32,
        )?;
        let identity = r.identity()?;
        let termination_identity = r.identity()?;
        let cause = match r.u32() {
            1 => CompletionCause::ExitDeclared,
            2 => CompletionCause::StartFailed,
            3 => CompletionCause::InitializationFailed,
            4 => CompletionCause::Fault,
            5 => CompletionCause::Killed,
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        let actor = match r.u32() {
            1 => CompletionActor::ProcessSelf,
            2 => CompletionActor::Kernel,
            3 => CompletionActor::AuthorizedController,
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        let status = r.u64();
        let lifecycle_epoch = r.u64();
        let address_space = r.optional(8, |r| Ok(r.pair()))?;
        let context = r.optional(52, |r| {
            let subject_kind = match r.u32() {
                0 => ReceivedSubjectKind::User,
                1 => ReceivedSubjectKind::BootRoot,
                2 => ReceivedSubjectKind::System,
                _ => return Err(KernelStatus::InvalidDescriptor),
            };
            Ok(CompletionContext {
                subject_kind,
                subject_id: r.u64(),
                subject_generation: r.u64(),
                workspace: r.u64(),
                workspace_generation: r.u32(),
                package_instance: r.u64(),
                process: r.object()?,
            })
        })?;
        let attachment_count =
            u8::try_from(r.u32()).map_err(|_| KernelStatus::InvalidDescriptor)?;
        let mut attachments = [None; COMPLETION_ATTACHMENT_SLOTS];
        for object in &mut attachments {
            *object = r.optional(12, Reader::object)?;
        }
        let termination = CompletionTermination {
            identity: termination_identity,
            cause,
            actor,
            status,
            lifecycle_epoch,
            address_space,
            context,
            attachment_count,
            attachments,
        };
        let finalized = CompletionFinalized {
            identity: r.identity()?,
            threads_released: u8::try_from(r.u32()).map_err(|_| KernelStatus::InvalidDescriptor)?,
            handles_closed: r.u64(),
        };
        let handle_table_closure = CompletionHandleClosure {
            identity: r.identity()?,
            pre_close_snapshot: r.array(),
            post_close_snapshot: r.array(),
            closed_handle_count: r.u32(),
        };
        let kind = r.u32();
        let outcome = match (r.u32(), r.u32()) {
            (1, next_generation) if next_generation != 0 => {
                CompletionAddressSpaceOutcome::Reclaimed { next_generation }
            }
            (2, 0) => CompletionAddressSpaceOutcome::Retired,
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        let closure_digest = r.array();
        let closure_identity = r.identity()?;
        let closure_epoch = r.u64();
        let closure_space = r.pair();
        let previous_generation = r.u32();
        let asid = r.u16();
        let root_index = r.u16();
        let root_generation = r.u32();
        let root_gpa = r.u64();
        let target_harts = r.u64();
        let initial_layout_seal_digest = r.array();
        let page_set_digest = r.array();
        let disposition_digest = r.array();
        let vm_leaf_digest = r.array();
        let resident_detach_digest = r.array();
        let scrubbed_digest = r.array();
        let leaf_count = r.u32();
        let unique_page_count = r.u32();
        let scrub_page_count = r.u32();
        let retained_page_count = r.u32();
        let remaining_attachment_count = r.u32();
        let remaining_owner_count = r.u32();
        let details = match kind {
            1 => CompletionAddressSpaceDetails::Published {
                historic_owner: r.pair(),
                pending_count: r.u32(),
                thread_set_digest: r.array(),
                current_view_count: r.u32(),
                current_view_digest: r.array(),
                release_digest: r.array(),
            },
            2 => {
                let details = CompletionAddressSpaceDetails::UnpublishedRollback {
                    boot_generation: r.u64(),
                    root_index: r.u32(),
                    role: r.u64(),
                    lease_digest: r.array(),
                    lease_count: r.u32(),
                    fault_closure_digest: r.array(),
                    released_borrow_count: r.u32(),
                };
                r.zeros(20)?;
                details
            }
            3 => {
                let details = CompletionAddressSpaceDetails::OrdinaryUnpublishedRollback {
                    permit: r.object()?,
                    authority: r.object()?,
                    launch: r.u64(),
                    lease_digest: r.array(),
                    lease_count: r.u32(),
                    fault_closure_digest: r.array(),
                };
                r.zeros(12)?;
                details
            }
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        let address_space_closure = CompletionAddressSpaceClosure {
            identity: closure_identity,
            lifecycle_epoch: closure_epoch,
            address_space: closure_space,
            closure_digest,
            previous_generation,
            asid,
            root_index,
            root_generation,
            root_gpa,
            target_harts,
            initial_layout_seal_digest,
            page_set_digest,
            disposition_digest,
            vm_leaf_digest,
            resident_detach_digest,
            scrubbed_digest,
            leaf_count,
            unique_page_count,
            scrub_page_count,
            retained_page_count,
            remaining_attachment_count,
            remaining_owner_count,
            outcome,
            details,
        };
        let ipc_closure = r.optional(20, Reader::identity)?;
        let device_closure = r.optional(24, |r| {
            Ok(CompletionDeviceClosure {
                identity: r.identity()?,
                device_count: r.u32(),
            })
        })?;
        r.zeros(8)?;
        debug_assert_eq!(r.at, COMPLETION_RECORD_BYTES);
        let observation = Self {
            identity,
            termination,
            finalized,
            handle_table_closure,
            address_space_closure,
            ipc_closure,
            device_closure,
        };
        observation.validate()?;
        Ok(observation)
    }
}

/// Immutable journal framing around one original, fully validated CompletionRecord.
/// `boot_generation` is the authenticated current-generation label; this codec does not claim
/// that the value is globally unique across full Kernel restarts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompletionHistoryHeader {
    store_id: [u8; 32],
    previous: Option<RawStoreRefObservation>,
    boot_generation: u64,
    journal_sequence: u64,
    ack_outcome: ProcessCompletionAckOutcome,
}

impl CompletionHistoryHeader {
    pub fn new(
        store_id: [u8; 32],
        previous: Option<RawStoreRefObservation>,
        boot_generation: u64,
        journal_sequence: u64,
        ack_outcome: ProcessCompletionAckOutcome,
    ) -> Option<Self> {
        let value = Self {
            store_id,
            previous,
            boot_generation,
            journal_sequence,
            ack_outcome,
        };
        value.is_well_formed().then_some(value)
    }

    fn is_well_formed(self) -> bool {
        self.store_id != [0; 32]
            && self.boot_generation != 0
            && self.journal_sequence != 0
            && self.previous.is_none_or(|previous| {
                previous.object_id() != [0; 32]
                    && previous.ref_sequence() != 0
                    && previous.ref_sequence() != u64::MAX
            })
    }

    pub const fn store_id(self) -> [u8; 32] {
        self.store_id
    }

    pub const fn previous(self) -> Option<RawStoreRefObservation> {
        self.previous
    }

    pub const fn boot_generation(self) -> u64 {
        self.boot_generation
    }

    pub const fn journal_sequence(self) -> u64 {
        self.journal_sequence
    }

    pub const fn ack_outcome(self) -> ProcessCompletionAckOutcome {
        self.ack_outcome
    }
}

/// Borrowed encoded body. Parsing validates the full original CompletionRecord but retains only
/// its byte slice, avoiding a second 1280-byte owned record entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompletionHistoryView<'a> {
    header: CompletionHistoryHeader,
    body: &'a [u8],
}

impl<'a> CompletionHistoryView<'a> {
    pub fn new(
        header: CompletionHistoryHeader,
        body: &'a [u8],
    ) -> Result<Self, KernelStatus> {
        require(header.is_well_formed() && body.len() == COMPLETION_RECORD_BYTES)?;
        let record = CompletionRecordObservation::decode(body)?;
        validate_history_ack(header.ack_outcome, record.identity.process.generation)?;
        Ok(Self { header, body })
    }

    pub const fn header(self) -> CompletionHistoryHeader {
        self.header
    }

    pub const fn body(self) -> &'a [u8] {
        self.body
    }

    /// Write the canonical fixed frame. Validation happens before output is modified.
    pub fn encode_into(
        self,
        output: &mut [u8; COMPLETION_HISTORY_BYTES],
    ) -> Result<(), KernelStatus> {
        let checked = Self::new(self.header, self.body)?;
        output.fill(0);
        let mut w = Writer {
            bytes: output,
            at: 0,
        };
        w.bytes(b"SOSCMPH1");
        w.u32(COMPLETION_HISTORY_REVISION);
        w.u32(COMPLETION_HISTORY_HEADER_BYTES as u32);
        w.bytes(&checked.header.store_id);
        if let Some(previous) = checked.header.previous {
            w.bytes(&previous.object_id());
            w.u64(previous.ref_sequence());
        } else {
            w.zero(32);
            w.u64(0);
        }
        w.u64(checked.header.boot_generation);
        w.u64(checked.header.journal_sequence);
        w.u64(completion_ack_word(checked.header.ack_outcome));
        w.bytes(checked.body);
        debug_assert_eq!(w.at, COMPLETION_HISTORY_BYTES);
        Ok(())
    }

    pub fn parse(bytes: &'a [u8]) -> Result<Self, KernelStatus> {
        require(bytes.len() == COMPLETION_HISTORY_BYTES)?;
        let mut r = Reader { bytes, at: 0 };
        require(r.array::<8>() == *b"SOSCMPH1")?;
        require(
            r.u32() == COMPLETION_HISTORY_REVISION
                && r.u32() == COMPLETION_HISTORY_HEADER_BYTES as u32,
        )?;
        let store_id = r.array::<32>();
        let previous_id = r.array::<32>();
        let previous_sequence = r.u64();
        let previous = if previous_id == [0; 32] && previous_sequence == 0 {
            None
        } else {
            require(
                previous_id != [0; 32]
                    && previous_sequence != 0
                    && previous_sequence != u64::MAX,
            )?;
            Some(
                RawStoreRefObservation::new(previous_id, previous_sequence)
                    .ok_or(KernelStatus::InvalidDescriptor)?,
            )
        };
        let boot_generation = r.u64();
        let journal_sequence = r.u64();
        let ack_word = r.u64();
        require(store_id != [0; 32] && boot_generation != 0 && journal_sequence != 0)?;
        require(r.at == COMPLETION_HISTORY_HEADER_BYTES)?;
        let body = &bytes[COMPLETION_HISTORY_HEADER_BYTES..];
        let record = CompletionRecordObservation::decode(body)?;
        let ack_outcome =
            decode_completion_ack_word(ack_word, Some(record.identity.process.generation))?;
        let header = CompletionHistoryHeader::new(
            store_id,
            previous,
            boot_generation,
            journal_sequence,
            ack_outcome,
        )
        .ok_or(KernelStatus::InvalidDescriptor)?;
        Ok(Self { header, body })
    }
}

pub fn completion_ack_word(outcome: ProcessCompletionAckOutcome) -> u64 {
    match outcome {
        ProcessCompletionAckOutcome::Acknowledged => 0,
        ProcessCompletionAckOutcome::HistoryReplaced { generation } => {
            (u64::from(generation) << 32) | 1
        }
    }
}

pub fn decode_completion_ack_word(
    word: u64,
    expected_generation: Option<u32>,
) -> Result<ProcessCompletionAckOutcome, KernelStatus> {
    let (outcome, result_words) = if word == 0 {
        (ProcessCompletionAckOutcome::Acknowledged, [0, 0, 0])
    } else {
        require(word as u32 == 1)?;
        let generation = (word >> 32) as u32;
        require(
            generation != 0
                && u64::from(generation) <= crate::kernel_abi::RawHandle::GENERATION_MASK,
        )?;
        (
            ProcessCompletionAckOutcome::HistoryReplaced { generation },
            [1, u64::from(generation), 0],
        )
    };
    match expected_generation {
        Some(expected_generation) => {
            let checked = ProcessCompletionAckOutcome::from_result_words(
                result_words,
                expected_generation,
            )
            .ok_or(KernelStatus::InvalidDescriptor)?;
            require(checked == outcome)?;
            Ok(checked)
        }
        None => Ok(outcome),
    }
}

fn validate_history_ack(
    outcome: ProcessCompletionAckOutcome,
    expected_generation: u32,
) -> Result<(), KernelStatus> {
    let decoded = decode_completion_ack_word(
        completion_ack_word(outcome),
        Some(expected_generation),
    )?;
    require(decoded == outcome)
}

struct Writer<'a> {
    bytes: &'a mut [u8],
    at: usize,
}
impl Writer<'_> {
    fn bytes(&mut self, value: &[u8]) {
        self.bytes[self.at..self.at + value.len()].copy_from_slice(value);
        self.at += value.len();
    }
    fn zero(&mut self, size: usize) {
        self.at += size;
    }
    fn u16(&mut self, value: u16) {
        self.bytes(&value.to_le_bytes());
    }
    fn u32(&mut self, value: u32) {
        self.bytes(&value.to_le_bytes());
    }
    fn u64(&mut self, value: u64) {
        self.bytes(&value.to_le_bytes());
    }
    fn pair(&mut self, value: (u32, u32)) {
        self.u32(value.0);
        self.u32(value.1);
    }
    fn object(&mut self, value: CompletionObjectIdentity) {
        self.u16(value.kind as u16);
        self.u16(0);
        self.pair((value.slot, value.generation));
    }
    fn identity(&mut self, value: CompletionExitIdentity) {
        self.object(value.process);
        self.u64(value.exit);
    }
}
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl Reader<'_> {
    fn array<const N: usize>(&mut self) -> [u8; N] {
        let value = self.bytes[self.at..self.at + N].try_into().unwrap();
        self.at += N;
        value
    }
    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.array())
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.array())
    }
    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.array())
    }
    fn pair(&mut self) -> (u32, u32) {
        (self.u32(), self.u32())
    }
    fn zeros(&mut self, size: usize) -> Result<(), KernelStatus> {
        require(self.bytes[self.at..self.at + size].iter().all(|b| *b == 0))?;
        self.at += size;
        Ok(())
    }
    fn object(&mut self) -> Result<CompletionObjectIdentity, KernelStatus> {
        let kind = HandleType::from_tag(self.u16()).ok_or(KernelStatus::InvalidDescriptor)?;
        require(self.u16() == 0)?;
        Ok(CompletionObjectIdentity {
            kind,
            slot: self.u32(),
            generation: self.u32(),
        })
    }
    fn identity(&mut self) -> Result<CompletionExitIdentity, KernelStatus> {
        Ok(CompletionExitIdentity {
            process: self.object()?,
            exit: self.u64(),
        })
    }
    fn optional<T>(
        &mut self,
        size: usize,
        read: impl FnOnce(&mut Self) -> Result<T, KernelStatus>,
    ) -> Result<Option<T>, KernelStatus> {
        match self.u32() {
            0 => {
                self.zeros(size)?;
                Ok(None)
            }
            1 => read(self).map(Some),
            _ => Err(KernelStatus::InvalidDescriptor),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn object(kind: HandleType, slot: u32, generation: u32) -> CompletionObjectIdentity {
        CompletionObjectIdentity {
            kind,
            slot,
            generation,
        }
    }
    fn fixture() -> CompletionRecordObservation {
        let identity = CompletionExitIdentity {
            process: object(HandleType::Process, 0x10203, 0x40506),
            exit: 0x0708090a0b0c0d0e,
        };
        let mut attachments = [None; 32];
        attachments[0] = Some(object(HandleType::Clock, 0x21222324, 0x25262728));
        attachments[31] = Some(object(
            HandleType::BootMemoryHandoff,
            0x31323334,
            0x35363738,
        ));
        CompletionRecordObservation {
            identity,
            termination: CompletionTermination {
                identity,
                cause: CompletionCause::Fault,
                actor: CompletionActor::AuthorizedController,
                status: 0x1112131415161718,
                lifecycle_epoch: 0x4142434445464748,
                address_space: Some((0x51525354, 0x55565758)),
                context: Some(CompletionContext {
                    subject_kind: ReceivedSubjectKind::System,
                    subject_id: 0x6162636465666768,
                    subject_generation: 0x7172737475767778,
                    workspace: 0x8182838485868788,
                    workspace_generation: 0x91929394,
                    package_instance: 0x6162636465666768,
                    process: identity.process,
                }),
                attachment_count: 2,
                attachments,
            },
            finalized: CompletionFinalized {
                identity,
                threads_released: 0xa1,
                handles_closed: 0xa2a3a4a5a6a7a8a9,
            },
            handle_table_closure: CompletionHandleClosure {
                identity,
                pre_close_snapshot: [0xb1; 32],
                post_close_snapshot: [0xb2; 32],
                closed_handle_count: 0xb3b4b5b6,
            },
            address_space_closure: CompletionAddressSpaceClosure {
                identity,
                lifecycle_epoch: 0xc1c2c3c4c5c6c7c8,
                address_space: (0xd1d2d3d4, 0xd5d6d7d8),
                previous_generation: 0xe1e2e3e4,
                outcome: CompletionAddressSpaceOutcome::Reclaimed {
                    next_generation: 0xe5e6e7e8,
                },
                asid: 0xf1f2,
                root_index: 0xf3f4,
                root_generation: 0xf5f6f7f8,
                root_gpa: 0x0102030405060708,
                target_harts: 0x090a0b0c0d0e0f10,
                closure_digest: [0x11; 32],
                initial_layout_seal_digest: [0x12; 32],
                page_set_digest: [0x13; 32],
                disposition_digest: [0x14; 32],
                vm_leaf_digest: [0x15; 32],
                resident_detach_digest: [0x16; 32],
                scrubbed_digest: [0x17; 32],
                leaf_count: 0x18191a1b,
                unique_page_count: 0x1c1d1e1f,
                scrub_page_count: 0x20212223,
                retained_page_count: 0x24252627,
                remaining_attachment_count: 0x28292a2b,
                remaining_owner_count: 0x2c2d2e2f,
                details: CompletionAddressSpaceDetails::Published {
                    historic_owner: (0x30313233, 0x34353637),
                    pending_count: 0x38393a3b,
                    thread_set_digest: [0x3c; 32],
                    current_view_count: 0x3d3e3f40,
                    current_view_digest: [0x41; 32],
                    release_digest: [0x42; 32],
                },
            },
            ipc_closure: Some(identity),
            device_closure: Some(CompletionDeviceClosure {
                identity,
                device_count: 0x43444546,
            }),
        }
    }
    fn put(bytes: &mut [u8], at: usize, value: u64, size: usize) {
        bytes[at..at + size].copy_from_slice(&value.to_le_bytes()[..size]);
    }
    fn process(bytes: &mut [u8], at: usize) {
        put(bytes, at, 4, 2);
        put(bytes, at + 4, 0x10203, 4);
        put(bytes, at + 8, 0x40506, 4);
    }
    fn identity(bytes: &mut [u8], at: usize) {
        process(bytes, at);
        put(bytes, at + 12, 0x0708090a0b0c0d0e, 8);
    }
    /// Absolute offsets and literals are independent of codec cursors and DTO field reads.
    fn published_oracle() -> [u8; 1280] {
        let mut b = [0; 1280];
        b[..8].copy_from_slice(b"SOSCOMP1");
        put(&mut b, 8, 1, 4);
        put(&mut b, 12, 1280, 4);
        for at in [16, 36, 664, 696, 828, 1224, 1248] {
            identity(&mut b, at);
        }
        for (at, value, size) in [
            (56, 4, 4),
            (60, 3, 4),
            (64, 0x1112131415161718, 8),
            (72, 0x4142434445464748, 8),
            (80, 1, 4),
            (84, 0x51525354, 4),
            (88, 0x55565758, 4),
            (92, 1, 4),
            (96, 2, 4),
            (100, 0x6162636465666768, 8),
            (108, 0x7172737475767778, 8),
            (116, 0x8182838485868788, 8),
            (124, 0x91929394, 4),
            (128, 0x6162636465666768, 8),
            (148, 2, 4),
            (152, 1, 4),
            (156, 8, 2),
            (160, 0x21222324, 4),
            (164, 0x25262728, 4),
            (648, 1, 4),
            (652, 32, 2),
            (656, 0x31323334, 4),
            (660, 0x35363738, 4),
            (684, 0xa1, 4),
            (688, 0xa2a3a4a5a6a7a8a9, 8),
            (780, 0xb3b4b5b6, 4),
            (784, 1, 4),
            (788, 1, 4),
            (792, 0xe5e6e7e8, 4),
            (848, 0xc1c2c3c4c5c6c7c8, 8),
            (856, 0xd1d2d3d4, 4),
            (860, 0xd5d6d7d8, 4),
            (864, 0xe1e2e3e4, 4),
            (868, 0xf1f2, 2),
            (870, 0xf3f4, 2),
            (872, 0xf5f6f7f8, 4),
            (876, 0x0102030405060708, 8),
            (884, 0x090a0b0c0d0e0f10, 8),
            (1084, 0x18191a1b, 4),
            (1088, 0x1c1d1e1f, 4),
            (1092, 0x20212223, 4),
            (1096, 0x24252627, 4),
            (1100, 0x28292a2b, 4),
            (1104, 0x2c2d2e2f, 4),
            (1108, 0x30313233, 4),
            (1112, 0x34353637, 4),
            (1116, 0x38393a3b, 4),
            (1152, 0x3d3e3f40, 4),
            (1220, 1, 4),
            (1244, 1, 4),
            (1268, 0x43444546, 4),
        ] {
            put(&mut b, at, value, size);
        }
        process(&mut b, 136);
        for (at, value) in [
            (716, 0xb1),
            (748, 0xb2),
            (796, 0x11),
            (892, 0x12),
            (924, 0x13),
            (956, 0x14),
            (988, 0x15),
            (1020, 0x16),
            (1052, 0x17),
            (1120, 0x3c),
            (1156, 0x41),
            (1188, 0x42),
        ] {
            b[at..at + 32].fill(value);
        }
        b
    }
    #[test]
    fn complete_wire_matches_independent_all_field_offsets() {
        let original = fixture();
        let mut output = [0xff; 1280];
        original.encode_into(&mut output).unwrap();
        assert_eq!(output, published_oracle());
        assert_eq!(
            CompletionRecordObservation::decode(&published_oracle()),
            Ok(original)
        );
    }
    #[test]
    fn rollback_details_preserve_all_fields_and_zero_the_unused_union() {
        for ordinary in [false, true] {
            let mut original = fixture();
            let mut expected = published_oracle();
            expected[1108..1220].fill(0);
            original.address_space_closure.outcome = CompletionAddressSpaceOutcome::Retired;
            put(&mut expected, 788, 2, 4);
            put(&mut expected, 792, 0, 4);
            original.address_space_closure.details = if ordinary {
                put(&mut expected, 784, 3, 4);
                for (at, v, n) in [
                    (1108, 9, 2),
                    (1112, 0x48, 4),
                    (1116, 0x49, 4),
                    (1120, 17, 2),
                    (1124, 0x4a, 4),
                    (1128, 0x4b, 4),
                    (1132, 0x4c4d4e4f50515253, 8),
                    (1172, 0x55, 4),
                ] {
                    put(&mut expected, at, v, n);
                }
                expected[1140..1172].fill(0x54);
                expected[1176..1208].fill(0x56);
                CompletionAddressSpaceDetails::OrdinaryUnpublishedRollback {
                    permit: object(HandleType::StartPermit, 0x48, 0x49),
                    authority: object(HandleType::LaunchAuthority, 0x4a, 0x4b),
                    launch: 0x4c4d4e4f50515253,
                    lease_digest: [0x54; 32],
                    lease_count: 0x55,
                    fault_closure_digest: [0x56; 32],
                }
            } else {
                put(&mut expected, 784, 2, 4);
                for (at, v, n) in [
                    (1108, 0x5758595a5b5c5d5e, 8),
                    (1116, 0x5f, 4),
                    (1120, 0x6061626364656667, 8),
                    (1160, 0x69, 4),
                    (1196, 0x6b, 4),
                ] {
                    put(&mut expected, at, v, n);
                }
                expected[1128..1160].fill(0x68);
                expected[1164..1196].fill(0x6a);
                CompletionAddressSpaceDetails::UnpublishedRollback {
                    boot_generation: 0x5758595a5b5c5d5e,
                    root_index: 0x5f,
                    role: 0x6061626364656667,
                    lease_digest: [0x68; 32],
                    lease_count: 0x69,
                    fault_closure_digest: [0x6a; 32],
                    released_borrow_count: 0x6b,
                }
            };
            let mut output = [0xff; 1280];
            original.encode_into(&mut output).unwrap();
            assert_eq!(output, expected);
            assert_eq!(CompletionRecordObservation::decode(&expected), Ok(original));
            for at in if ordinary { 1208..1220 } else { 1200..1220 } {
                let mut bad = expected;
                bad[at] = 1;
                assert!(CompletionRecordObservation::decode(&bad).is_err());
            }
        }
    }
    #[test]
    fn optional_facts_subjects_and_full_attachment_capacity_roundtrip() {
        for kind in [
            ReceivedSubjectKind::User,
            ReceivedSubjectKind::BootRoot,
            ReceivedSubjectKind::System,
        ] {
            for present in [false, true] {
                let mut original = fixture();
                let c = original.termination.context.as_mut().unwrap();
                c.subject_kind = kind;
                if kind == ReceivedSubjectKind::User {
                    c.subject_generation = 0;
                }
                if !present {
                    original.termination.context = None;
                    original.termination.address_space = None;
                    original.ipc_closure = None;
                    original.device_closure = None;
                }
                original.termination.attachments = [Some(object(HandleType::Buffer, 0, 1)); 32];
                original.termination.attachment_count = 32;
                let mut output = [0xff; 1280];
                original.encode_into(&mut output).unwrap();
                assert_eq!(CompletionRecordObservation::decode(&output), Ok(original));
                if !present {
                    for range in [80..92, 92..148, 1220..1244, 1244..1272] {
                        assert!(output[range.clone()].iter().all(|b| *b == 0));
                        for at in range.start + 4..range.end {
                            let mut bad = output;
                            bad[at] = 1;
                            assert!(CompletionRecordObservation::decode(&bad).is_err());
                        }
                    }
                }
            }
        }
        let mut original = fixture();
        original.termination.attachments = [None; 32];
        original.termination.attachment_count = 0;
        let mut output = [0xff; 1280];
        original.encode_into(&mut output).unwrap();
        assert!(output[152..664].iter().all(|b| *b == 0));
        assert_eq!(CompletionRecordObservation::decode(&output), Ok(original));
    }
    #[test]
    fn malformed_framing_options_tags_and_duplicate_identities_are_rejected() {
        let good = published_oracle();
        for len in 0..1280 {
            assert!(CompletionRecordObservation::decode(&good[..len]).is_err());
        }
        let mut long = [0; 1281];
        long[..1280].copy_from_slice(&good);
        assert!(CompletionRecordObservation::decode(&long).is_err());
        for (at, value, size) in [
            (0, 0, 1),
            (8, 2, 4),
            (12, 1279, 4),
            (56, 0, 4),
            (60, 4, 4),
            (80, 2, 4),
            (92, 2, 4),
            (96, 3, 4),
            (148, 33, 4),
            (152, 2, 4),
            (168, 2, 4),
            (652, 22, 2),
            (684, 256, 4),
            (784, 4, 4),
            (788, 0, 4),
            (792, 0, 4),
            (1220, 2, 4),
            (1244, 2, 4),
            (36 + 4, 9, 4),
            (664 + 4, 9, 4),
            (696 + 4, 9, 4),
            (828 + 4, 9, 4),
            (1224 + 4, 9, 4),
            (1248 + 4, 9, 4),
        ] {
            let mut bad = good;
            put(&mut bad, at, value, size);
            assert!(
                CompletionRecordObservation::decode(&bad).is_err(),
                "offset {at}"
            );
        }
        for at in [
            18, 38, 138, 158, 654, 666, 698, 830, 1226, 1250, 1272, 1273, 1274, 1275, 1276, 1277,
            1278, 1279,
        ] {
            let mut bad = good;
            bad[at] = 1;
            assert!(
                CompletionRecordObservation::decode(&bad).is_err(),
                "reserved {at}"
            );
        }
        for at in 172..184 {
            let mut bad = good;
            bad[at] = 1;
            assert!(CompletionRecordObservation::decode(&bad).is_err());
        }
    }
    #[test]
    fn rejected_encoding_leaves_output_untouched_and_zero_digests_are_legal() {
        let mut original = fixture();
        original.termination.attachment_count = 3;
        let mut output = [0xa5; 1280];
        assert!(original.encode_into(&mut output).is_err());
        assert_eq!(output, [0xa5; 1280]);
        original = fixture();
        original.address_space_closure.closure_digest = [0; 32];
        original.handle_table_closure.pre_close_snapshot = [0; 32];
        original.encode_into(&mut output).unwrap();
        assert_eq!(CompletionRecordObservation::decode(&output), Ok(original));
    }

    fn history_frame(
        outcome: ProcessCompletionAckOutcome,
        previous: Option<RawStoreRefObservation>,
    ) -> [u8; COMPLETION_HISTORY_BYTES] {
        let record = fixture();
        let mut body = [0; COMPLETION_RECORD_BYTES];
        record.encode_into(&mut body).unwrap();
        let header = CompletionHistoryHeader::new([0x31; 32], previous, 7, 9, outcome).unwrap();
        let view = CompletionHistoryView::new(header, &body).unwrap();
        let mut output = [0xa5; COMPLETION_HISTORY_BYTES];
        view.encode_into(&mut output).unwrap();
        output
    }

    #[test]
    fn history_v1_round_trips_ack_and_replaced_with_exact_header_offsets() {
        let record = fixture();
        let generation = record.identity.process.generation;
        let previous = RawStoreRefObservation::new([0x42; 32], 17).unwrap();
        for (outcome, previous) in [
            (ProcessCompletionAckOutcome::Acknowledged, None),
            (
                ProcessCompletionAckOutcome::HistoryReplaced {
                    generation: generation + 1,
                },
                Some(previous),
            ),
        ] {
            let bytes = history_frame(outcome, previous);
            assert_eq!(&bytes[..8], b"SOSCMPH1");
            assert_eq!(u32::from_le_bytes(bytes[8..12].try_into().unwrap()), 1);
            assert_eq!(u32::from_le_bytes(bytes[12..16].try_into().unwrap()), 112);
            assert_eq!(&bytes[16..48], &[0x31; 32]);
            assert_eq!(u64::from_le_bytes(bytes[88..96].try_into().unwrap()), 7);
            assert_eq!(u64::from_le_bytes(bytes[96..104].try_into().unwrap()), 9);
            assert_eq!(
                u64::from_le_bytes(bytes[104..112].try_into().unwrap()),
                completion_ack_word(outcome)
            );
            assert_eq!(&bytes[112..], &fixture_bytes());
            let view = CompletionHistoryView::parse(&bytes).unwrap();
            assert_eq!(view.header().store_id(), [0x31; 32]);
            assert_eq!(view.header().previous(), previous);
            assert_eq!(view.header().boot_generation(), 7);
            assert_eq!(view.header().journal_sequence(), 9);
            assert_eq!(view.header().ack_outcome(), outcome);
            assert_eq!(view.body(), &bytes[112..]);
        }
    }

    fn fixture_bytes() -> [u8; COMPLETION_RECORD_BYTES] {
        let mut bytes = [0; COMPLETION_RECORD_BYTES];
        fixture().encode_into(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn history_v1_rejects_noncanonical_header_and_previous_reference_pairs() {
        let good = history_frame(ProcessCompletionAckOutcome::Acknowledged, None);
        assert!(CompletionHistoryView::parse(&good[..COMPLETION_HISTORY_BYTES - 1]).is_err());
        let mut long = [0; COMPLETION_HISTORY_BYTES + 1];
        long[..COMPLETION_HISTORY_BYTES].copy_from_slice(&good);
        assert!(CompletionHistoryView::parse(&long).is_err());
        for (at, value, size) in [
            (0, 0, 1),
            (8, 2, 4),
            (12, 111, 4),
            (88, 0, 8),
            (96, 0, 8),
            (80, 1, 8), // None cannot carry a sequence without an object ID.
            (48, 1, 1), // Nor can it carry an object ID without a sequence.
            (80, u64::MAX, 8),
        ] {
            let mut bad = good;
            put(&mut bad, at, value, size);
            assert!(CompletionHistoryView::parse(&bad).is_err(), "offset {at}");
        }
        let mut zero_store = good;
        zero_store[16..48].fill(0);
        assert!(CompletionHistoryView::parse(&zero_store).is_err());
        let mut max_previous_sequence = good;
        max_previous_sequence[48..80].fill(0x42);
        put(&mut max_previous_sequence, 80, u64::MAX, 8);
        assert!(CompletionHistoryView::parse(&max_previous_sequence).is_err());
        let mut bad_body = good;
        bad_body[112] ^= 1;
        assert!(CompletionHistoryView::parse(&bad_body).is_err());
    }

    #[test]
    fn history_v1_rejects_ack_tag_generation_and_raw_handle_mask_errors() {
        let record = fixture();
        let generation = record.identity.process.generation;
        let replaced = history_frame(
            ProcessCompletionAckOutcome::HistoryReplaced {
                generation: generation + 1,
            },
            None,
        );
        for bad_word in [
            1, // HistoryReplaced tag with a zero generation.
            (u64::from(generation + 1) << 32) | 2,
            (u64::from(generation) << 32) | 1,
            (u64::from(crate::kernel_abi::RawHandle::GENERATION_MASK as u32 + 1) << 32) | 1,
        ] {
            let mut bad = replaced;
            put(&mut bad, 104, bad_word, 8);
            assert!(CompletionHistoryView::parse(&bad).is_err());
        }

        let outcome = ProcessCompletionAckOutcome::HistoryReplaced {
            generation: generation + 1,
        };
        let mut body = [0; COMPLETION_RECORD_BYTES];
        record.encode_into(&mut body).unwrap();
        let malformed_header = CompletionHistoryHeader {
            store_id: [0; 32],
            previous: None,
            boot_generation: 7,
            journal_sequence: 9,
            ack_outcome: outcome,
        };
        let mut untouched = [0xa5; COMPLETION_HISTORY_BYTES];
        let malformed_view = CompletionHistoryView {
            header: malformed_header,
            body: &body,
        };
        assert!(malformed_view.encode_into(&mut untouched).is_err());
        assert_eq!(untouched, [0xa5; COMPLETION_HISTORY_BYTES]);
    }
}
