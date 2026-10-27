//! One-way projection of the original kernel-minted completion into historical data.
use crate::capability::{ObjectRef, MAX_HANDLES_PER_PROCESS};
use crate::lifecycle::{
    AddressSpaceClosureKind, AddressSpaceClosureOutcome, CompletionRecord, ExecutionSubject,
    TerminationActor, TerminationCause,
};
use shared::completion_record::*;
use shared::kernel_abi::{KernelStatus, ReceivedSubjectKind};

const _: () = assert!(MAX_HANDLES_PER_PROCESS == COMPLETION_ATTACHMENT_SLOTS);

fn object(value: ObjectRef) -> CompletionObjectIdentity {
    CompletionObjectIdentity {
        kind: value.kind,
        slot: value.slot,
        generation: value.generation,
    }
}
fn identity(process: ObjectRef, exit: crate::lifecycle::ExitOperationId) -> CompletionExitIdentity {
    CompletionExitIdentity {
        process: object(process),
        exit: exit.raw(),
    }
}

impl CompletionRecord {
    /// Serialize the entire immutable record. This does not consume a proof, ACK, or grant.
    /// The caller still authorizes the exact Process/Exit before delivering these bytes.
    pub fn encode_observation_into(
        &self,
        output: &mut [u8; COMPLETION_RECORD_BYTES],
    ) -> Result<(), KernelStatus> {
        let t = &self.termination;
        let context = t.context.map(|c| {
            let (subject_kind, subject_id, subject_generation) = match c.subject {
                ExecutionSubject::User(user) => (ReceivedSubjectKind::User, user.raw(), 0),
                ExecutionSubject::BootRoot { generation, role } => {
                    (ReceivedSubjectKind::BootRoot, role.raw(), generation.raw())
                }
                ExecutionSubject::System {
                    assembly,
                    package_instance,
                } => (
                    ReceivedSubjectKind::System,
                    package_instance.raw(),
                    assembly.raw(),
                ),
            };
            CompletionContext {
                subject_kind,
                subject_id,
                subject_generation,
                workspace: c.workspace.workspace.raw(),
                workspace_generation: c.workspace.generation,
                package_instance: c.package_instance.raw(),
                process: object(c.process),
            }
        });
        let a = self.address_space_closure;
        // Each closure kind and its details are written together by the closure constructor in
        // this same synchronous path, so the per-kind accessors cannot miss after the exact
        // `kind()` dispatch above; a violation is a constructor bug and panics.
        let details = match a.kind() {
            AddressSpaceClosureKind::PublishedD90 => {
                let d = a
                    .published_details()
                    .expect("PublishedD90 kind carries its details");
                let owner = d.historic_owner();
                CompletionAddressSpaceDetails::Published {
                    historic_owner: (owner.slot, owner.generation),
                    pending_count: d.pending_count(),
                    thread_set_digest: d.thread_set_digest(),
                    current_view_count: d.current_view_count(),
                    current_view_digest: d.current_view_digest(),
                    release_digest: d.release_digest(),
                }
            }
            AddressSpaceClosureKind::UnpublishedRollback => {
                let d = a
                    .unpublished_rollback_details()
                    .expect("UnpublishedRollback kind carries its details");
                CompletionAddressSpaceDetails::UnpublishedRollback {
                    boot_generation: d.boot_generation().raw(),
                    root_index: d.root_index(),
                    role: d.role().raw(),
                    lease_digest: d.lease_digest(),
                    lease_count: d.lease_count(),
                    fault_closure_digest: d.fault_closure_digest(),
                    released_borrow_count: d.released_borrow_count(),
                }
            }
            AddressSpaceClosureKind::OrdinaryUnpublishedRollback => {
                let d = a
                    .ordinary_unpublished_rollback_details()
                    .expect("OrdinaryUnpublishedRollback kind carries its details");
                CompletionAddressSpaceDetails::OrdinaryUnpublishedRollback {
                    permit: object(d.permit()),
                    authority: object(d.authority()),
                    launch: d.launch().raw(),
                    lease_digest: d.lease_digest(),
                    lease_count: d.lease_count(),
                    fault_closure_digest: d.fault_closure_digest(),
                }
            }
        };
        let h = self.handle_table_closure;
        let observation = CompletionRecordObservation {
            identity: identity(self.process, self.exit),
            termination: CompletionTermination {
                identity: identity(t.process, t.exit),
                cause: match t.cause {
                    TerminationCause::ExitDeclared => CompletionCause::ExitDeclared,
                    TerminationCause::StartFailed => CompletionCause::StartFailed,
                    TerminationCause::InitializationFailed => CompletionCause::InitializationFailed,
                    TerminationCause::Fault => CompletionCause::Fault,
                    TerminationCause::Killed => CompletionCause::Killed,
                },
                actor: match t.actor {
                    TerminationActor::ProcessSelf => CompletionActor::ProcessSelf,
                    TerminationActor::Kernel => CompletionActor::Kernel,
                    TerminationActor::AuthorizedController => CompletionActor::AuthorizedController,
                },
                status: t.status,
                lifecycle_epoch: t.lifecycle_epoch.raw(),
                address_space: t.address_space.map(|v| (v.slot, v.generation)),
                context,
                attachment_count: t.attachment_count,
                attachments: t.attachments.map(|v| v.map(object)),
            },
            finalized: CompletionFinalized {
                identity: identity(self.finalized.process, self.finalized.exit),
                threads_released: self.finalized.threads_released,
                // usize -> u64 is lossless on both rv64 and host64.
                handles_closed: self.finalized.handles_closed as u64,
            },
            handle_table_closure: CompletionHandleClosure {
                identity: identity(h.process(), h.exit()),
                pre_close_snapshot: h.pre_close_snapshot().bytes(),
                post_close_snapshot: h.post_close_snapshot().bytes(),
                closed_handle_count: h.closed_handle_count(),
            },
            address_space_closure: CompletionAddressSpaceClosure {
                identity: identity(a.process(), a.exit()),
                lifecycle_epoch: a.lifecycle_epoch().raw(),
                address_space: (a.address_space().slot, a.address_space().generation),
                previous_generation: a.previous_generation(),
                outcome: match a.outcome() {
                    AddressSpaceClosureOutcome::Reclaimed { next_generation } => {
                        CompletionAddressSpaceOutcome::Reclaimed { next_generation }
                    }
                    AddressSpaceClosureOutcome::Retired => CompletionAddressSpaceOutcome::Retired,
                },
                asid: a.asid(),
                root_index: a.root().slot_for_authority(),
                root_generation: a.root().generation_for_authority(),
                root_gpa: a.root_gpa(),
                target_harts: a.target_harts(),
                closure_digest: a.closure_digest(),
                initial_layout_seal_digest: a.initial_layout_seal_digest(),
                page_set_digest: a.page_set_digest(),
                disposition_digest: a.disposition_digest(),
                vm_leaf_digest: a.vm_leaf_digest(),
                resident_detach_digest: a.resident_detach_digest(),
                scrubbed_digest: a.scrubbed_digest(),
                leaf_count: a.leaf_count(),
                unique_page_count: a.unique_page_count(),
                scrub_page_count: a.scrub_page_count(),
                retained_page_count: a.retained_page_count(),
                remaining_attachment_count: a.remaining_attachment_count(),
                remaining_owner_count: a.remaining_owner_count(),
                details,
            },
            ipc_closure: self.ipc_closure.map(|v| identity(v.process(), v.exit())),
            device_closure: self.device_closure.map(|v| CompletionDeviceClosure {
                identity: identity(v.driver(), v.exit()),
                device_count: v.device_count(),
            }),
        };
        observation.encode_into(output)
    }
}

/// Absolute-offset oracle over an existing completion, independent of the Shared DTO encoder.
#[cfg(test)]
pub(crate) fn assert_observation(record: &CompletionRecord) {
    use crate::lifecycle::*;
    fn put(b: &mut [u8], at: usize, value: u64, n: usize) {
        b[at..at + n].copy_from_slice(&value.to_le_bytes()[..n]);
    }
    fn obj(b: &mut [u8], at: usize, o: ObjectRef) {
        put(b, at, o.kind as u64, 2);
        put(b, at + 4, u64::from(o.slot), 4);
        put(b, at + 8, u64::from(o.generation), 4);
    }
    fn id(b: &mut [u8], at: usize, p: ObjectRef, e: ExitOperationId) {
        obj(b, at, p);
        put(b, at + 12, e.raw(), 8);
    }
    let mut expected = [0; COMPLETION_RECORD_BYTES];
    let b = &mut expected;
    b[..8].copy_from_slice(b"SOSCOMP1");
    put(b, 8, 1, 4);
    put(b, 12, 1280, 4);
    id(b, 16, record.process, record.exit);
    let t = &record.termination;
    id(b, 36, t.process, t.exit);
    put(
        b,
        56,
        match t.cause {
            TerminationCause::ExitDeclared => 1,
            TerminationCause::StartFailed => 2,
            TerminationCause::InitializationFailed => 3,
            TerminationCause::Fault => 4,
            TerminationCause::Killed => 5,
        },
        4,
    );
    put(
        b,
        60,
        match t.actor {
            TerminationActor::ProcessSelf => 1,
            TerminationActor::Kernel => 2,
            TerminationActor::AuthorizedController => 3,
        },
        4,
    );
    put(b, 64, t.status, 8);
    put(b, 72, t.lifecycle_epoch.raw(), 8);
    if let Some(a) = t.address_space {
        put(b, 80, 1, 4);
        put(b, 84, u64::from(a.slot), 4);
        put(b, 88, u64::from(a.generation), 4);
    }
    if let Some(c) = t.context {
        put(b, 92, 1, 4);
        let (kind, subject, generation) = match c.subject {
            ExecutionSubject::User(v) => (0, v.raw(), 0),
            ExecutionSubject::BootRoot { generation, role } => (1, role.raw(), generation.raw()),
            ExecutionSubject::System {
                assembly,
                package_instance,
            } => (2, package_instance.raw(), assembly.raw()),
        };
        put(b, 96, kind, 4);
        put(b, 100, subject, 8);
        put(b, 108, generation, 8);
        put(b, 116, c.workspace.workspace.raw(), 8);
        put(b, 124, u64::from(c.workspace.generation), 4);
        put(b, 128, c.package_instance.raw(), 8);
        obj(b, 136, c.process);
    }
    put(b, 148, u64::from(t.attachment_count), 4);
    for (slot, o) in t.attachments.iter().enumerate() {
        if let Some(o) = o {
            put(b, 152 + slot * 16, 1, 4);
            obj(b, 156 + slot * 16, *o);
        }
    }
    let f = record.finalized;
    id(b, 664, f.process, f.exit);
    put(b, 684, u64::from(f.threads_released), 4);
    put(b, 688, u64::try_from(f.handles_closed).unwrap(), 8);
    let h = record.handle_table_closure;
    id(b, 696, h.process(), h.exit());
    b[716..748].copy_from_slice(&h.pre_close_snapshot().bytes());
    b[748..780].copy_from_slice(&h.post_close_snapshot().bytes());
    put(b, 780, u64::from(h.closed_handle_count()), 4);
    let a = record.address_space_closure;
    put(
        b,
        784,
        match a.kind() {
            AddressSpaceClosureKind::PublishedD90 => 1,
            AddressSpaceClosureKind::UnpublishedRollback => 2,
            AddressSpaceClosureKind::OrdinaryUnpublishedRollback => 3,
        },
        4,
    );
    match a.outcome() {
        AddressSpaceClosureOutcome::Reclaimed { next_generation } => {
            put(b, 788, 1, 4);
            put(b, 792, u64::from(next_generation), 4);
        }
        AddressSpaceClosureOutcome::Retired => put(b, 788, 2, 4),
    }
    b[796..828].copy_from_slice(&a.closure_digest());
    id(b, 828, a.process(), a.exit());
    put(b, 848, a.lifecycle_epoch().raw(), 8);
    put(b, 856, u64::from(a.address_space().slot), 4);
    put(b, 860, u64::from(a.address_space().generation), 4);
    put(b, 864, u64::from(a.previous_generation()), 4);
    put(b, 868, u64::from(a.asid()), 2);
    put(b, 870, u64::from(a.root().slot_for_authority()), 2);
    put(b, 872, u64::from(a.root().generation_for_authority()), 4);
    put(b, 876, a.root_gpa(), 8);
    put(b, 884, a.target_harts(), 8);
    for (at, digest) in [
        (892, a.initial_layout_seal_digest()),
        (924, a.page_set_digest()),
        (956, a.disposition_digest()),
        (988, a.vm_leaf_digest()),
        (1020, a.resident_detach_digest()),
        (1052, a.scrubbed_digest()),
    ] {
        b[at..at + 32].copy_from_slice(&digest);
    }
    for (at, n) in [
        (1084, a.leaf_count()),
        (1088, a.unique_page_count()),
        (1092, a.scrub_page_count()),
        (1096, a.retained_page_count()),
        (1100, a.remaining_attachment_count()),
        (1104, a.remaining_owner_count()),
    ] {
        put(b, at, u64::from(n), 4);
    }
    if let Some(d) = a.published_details() {
        put(b, 1108, u64::from(d.historic_owner().slot), 4);
        put(b, 1112, u64::from(d.historic_owner().generation), 4);
        put(b, 1116, u64::from(d.pending_count()), 4);
        b[1120..1152].copy_from_slice(&d.thread_set_digest());
        put(b, 1152, u64::from(d.current_view_count()), 4);
        b[1156..1188].copy_from_slice(&d.current_view_digest());
        b[1188..1220].copy_from_slice(&d.release_digest());
    } else if let Some(d) = a.unpublished_rollback_details() {
        put(b, 1108, d.boot_generation().raw(), 8);
        put(b, 1116, u64::from(d.root_index()), 4);
        put(b, 1120, d.role().raw(), 8);
        b[1128..1160].copy_from_slice(&d.lease_digest());
        put(b, 1160, u64::from(d.lease_count()), 4);
        b[1164..1196].copy_from_slice(&d.fault_closure_digest());
        put(b, 1196, u64::from(d.released_borrow_count()), 4);
    } else {
        let d = a.ordinary_unpublished_rollback_details().unwrap();
        obj(b, 1108, d.permit());
        obj(b, 1120, d.authority());
        put(b, 1132, d.launch().raw(), 8);
        b[1140..1172].copy_from_slice(&d.lease_digest());
        put(b, 1172, u64::from(d.lease_count()), 4);
        b[1176..1208].copy_from_slice(&d.fault_closure_digest());
    }
    if let Some(i) = record.ipc_closure {
        put(b, 1220, 1, 4);
        id(b, 1224, i.process(), i.exit());
    }
    if let Some(d) = record.device_closure {
        put(b, 1244, 1, 4);
        id(b, 1248, d.driver(), d.exit());
        put(b, 1268, u64::from(d.device_count()), 4);
    }
    let mut actual = [0xff; COMPLETION_RECORD_BYTES];
    record.encode_observation_into(&mut actual).unwrap();
    assert_eq!(actual, expected);
    let decoded = CompletionRecordObservation::decode(&actual).unwrap();
    assert_eq!(decoded.identity, identity(record.process, record.exit));
    let mut malformed = *record;
    malformed.termination.exit =
        ExitOperationId::new(record.exit.raw().checked_add(1).unwrap()).unwrap();
    let mut untouched = [0xa5; COMPLETION_RECORD_BYTES];
    assert!(malformed.encode_observation_into(&mut untouched).is_err());
    assert_eq!(untouched, [0xa5; COMPLETION_RECORD_BYTES]);
}

/// A real Device authority receipt projected inside a ledger-identity fixture only.
/// This does not claim that this fixture ran the Process's physical finalizer or HS transport.
#[cfg(test)]
pub(crate) fn assert_device_observation(receipt: crate::device::DriverDeviceReclaimReceipt) {
    use crate::lifecycle::*;
    let handles: crate::capability::HandleTable<1> = crate::capability::HandleTable::new();
    let mut record = crate::lifecycle::test_ledger_completion_fixture(
        TerminationFact {
            process: receipt.driver(),
            exit: receipt.exit(),
            cause: TerminationCause::Killed,
            actor: TerminationActor::Kernel,
            status: 7,
            lifecycle_epoch: LifecycleEpoch::new(1).unwrap(),
            address_space: Some(AddressSpaceId {
                slot: 0,
                generation: 1,
            }),
            context: None,
            attachment_count: 0,
            attachments: [None; MAX_HANDLES_PER_PROCESS],
        },
        [0; 32],
        handles.snapshot_id(),
    );
    record.device_closure = Some(receipt);
    assert_observation(&record);
}
