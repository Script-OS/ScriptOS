//! Focused adversarial tests for the retained FaultWait receive/reply boundary.
//!
//! This is kept separate from the large fault test module so the wire round-trip and the
//! move-only preview tests remain easy to audit.  It is registered by `fault.rs`.

extern crate std;

use super::*;

type Authority = FaultDispatchAuthority<4, 2, 8>;

const PAGE: u64 = 4096;
const BASE: u64 = 0x0000_4000_0000;

fn space() -> AddressSpaceId {
    AddressSpaceId::new(0, 1).unwrap()
}
fn process() -> ObjectRef {
    ObjectRef::new(HandleType::Process, 0, 1).unwrap()
}
fn thread(slot: u32) -> ThreadKey {
    ThreadKey::new(slot, 1).unwrap()
}
fn life() -> LifecycleEpoch {
    LifecycleEpoch::new(3).unwrap()
}

fn origin() -> FaultOrigin {
    FaultOrigin {
        subject: ExecutionSubject::User(UserId::new(10).unwrap()),
        workspace: WorkspaceId::new(20).unwrap(),
        package_instance: PackageInstanceId::new(30).unwrap(),
    }
}

fn binding() -> PagerBinding {
    PagerBinding {
        address_space: space(),
        endpoint: ObjectRef::new(HandleType::Endpoint, 2, 1).unwrap(),
        pager: ObjectRef::new(HandleType::Process, 2, 1).unwrap(),
        epoch: PagerEpoch::new(1).unwrap(),
        budget: FaultBudgetPolicy {
            per_thread: 1,
            per_address_space: 2,
        },
    }
}

fn view() -> KernelMappingView {
    KernelMappingView {
        mapping: MappingId::new(100).unwrap(),
        epoch: 0,
        base: BASE,
        size: PAGE * 2,
        guard_low_size: 0,
        guard_high_size: 0,
        object: MemoryObjectId {
            slot: 7,
            generation: 1,
        },
        object_page_base: 0,
        kind: MappingObjectKind::SealedPackage,
        max_perms: MappingViewPerms {
            read: true,
            write: false,
            execute: true,
        },
        content_sealed: true,
        share: PageShareMode::Private,
        security_class: MemorySecurityClass::Ordinary,
        security_scope: SecurityScopeId::new(70).unwrap(),
        workspace: WorkspaceId::new(20).unwrap(),
        charge_owner: ChargeOwner {
            subject: origin().subject,
            workspace: origin().workspace,
            package_instance: origin().package_instance,
        },
        state: MappingViewState::Active,
    }
}

fn stack_view() -> KernelMappingView {
    KernelMappingView {
        mapping: MappingId::new(200).unwrap(),
        epoch: 0,
        base: BASE + 0x1000_0000,
        size: PAGE * 3,
        guard_low_size: 0,
        guard_high_size: 0,
        object: MemoryObjectId {
            slot: 8,
            generation: 1,
        },
        object_page_base: 0,
        kind: MappingObjectKind::Stack,
        max_perms: MappingViewPerms {
            read: true,
            write: true,
            execute: false,
        },
        content_sealed: false,
        share: PageShareMode::Private,
        security_class: MemorySecurityClass::Ordinary,
        security_scope: SecurityScopeId::new(70).unwrap(),
        workspace: WorkspaceId::new(20).unwrap(),
        charge_owner: ChargeOwner {
            subject: origin().subject,
            workspace: origin().workspace,
            package_instance: origin().package_instance,
        },
        state: MappingViewState::Active,
    }
}

fn registered() -> Authority {
    let mut authority = Authority::armed_for_test();
    authority
        .install_initial_fixture(space(), binding(), &[view(), stack_view()])
        .unwrap();
    authority
}

fn bind(authority: &mut Authority, slot: u32) {
    authority
        .bind_thread(thread(slot), process(), life(), space(), origin())
        .unwrap();
}

fn capture_bound(authority: &mut Authority, slot: u32, pc: u64) -> FaultId {
    match authority.dispatch_fault(
        thread(slot),
        BASE + 3,
        pc,
        AccessKind::Execute,
        FaultKind::NotPresent,
        false,
    ) {
        DispatchDecision::Captured(id) => id,
        other => panic!("expected captured fault, got {other:?}"),
    }
}

fn receive(authority: &mut Authority, id: FaultId) -> FaultContext {
    let route = binding();
    let prepared = authority
        .preflight_next_fault_delivery(route.endpoint, route.pager, route.epoch)
        .unwrap();
    assert_eq!(prepared.context().fault, id);
    authority.commit_fault_delivery(prepared)
}

#[test]
fn fault_capture_preview_drop_and_competing_capture_have_no_effect() {
    let mut authority = registered();
    bind(&mut authority, 0);
    let preview = authority
        .preflight_fault_capture(
            thread(0),
            BASE + 3,
            0x1111,
            AccessKind::Execute,
            FaultKind::NotPresent,
            false,
        )
        .unwrap();
    assert_eq!(authority.address_space_pending(space()), Ok(0));
    drop(preview);
    let first_preview = authority
        .preflight_fault_capture(
            thread(0),
            BASE + 3,
            0x1111,
            AccessKind::Execute,
            FaultKind::NotPresent,
            false,
        )
        .unwrap();
    let competing_capture = authority
        .preflight_fault_capture(
            thread(0),
            BASE + 3,
            0x1111,
            AccessKind::Execute,
            FaultKind::NotPresent,
            false,
        )
        .unwrap();
    let first = authority.commit_fault_capture(first_preview);
    assert_eq!(authority.address_space_pending(space()), Ok(1));
    assert!(authority
        .validate_prepared_fault_capture(&competing_capture)
        .is_err());
    let committed = receive(&mut authority, first);
    assert_eq!(committed.fault, first);
    assert_eq!(
        authority.reply_fault(committed.reply, FaultReplyResult::Cancel),
        Ok(FaultReplyOutcome::Cancelled)
    );
    assert_eq!(authority.address_space_pending(space()), Ok(0));
    let second = capture_bound(&mut authority, 0, 0x2222);
    assert_ne!(first.generation, second.generation);
}

#[test]
fn delivery_preview_drop_and_competing_commit_leave_stale_token_rejected() {
    let mut authority = registered();
    bind(&mut authority, 0);
    let id = capture_bound(&mut authority, 0, 0x3333);
    let route = binding();
    let dropped = authority
        .preflight_next_fault_delivery(route.endpoint, route.pager, route.epoch)
        .unwrap();
    assert_eq!(dropped.context().instruction_pc, 0x3333);
    drop(dropped);
    let held = authority
        .preflight_next_fault_delivery(route.endpoint, route.pager, route.epoch)
        .unwrap();
    let competing = authority
        .preflight_next_fault_delivery(route.endpoint, route.pager, route.epoch)
        .unwrap();
    assert_eq!(authority.commit_fault_delivery(held).fault, id);
    assert!(authority
        .validate_prepared_fault_delivery(&competing)
        .is_err());
    assert_eq!(authority.address_space_pending(space()), Ok(1));
}

#[test]
fn wire_roundtrip_authenticates_only_after_delivery_and_binds_route_epoch() {
    let mut authority = registered();
    bind(&mut authority, 0);
    let id = capture_bound(&mut authority, 0, 0x1234_5678);
    let route = binding();
    let queued = authority
        .fault_context(id, route.endpoint, route.pager, route.epoch, false)
        .unwrap();
    let reply = queued.reply.to_wire();
    let request = shared::fault_ipc::FaultReplyRequest {
        reply,
        expected_mapping_epoch: queued.mapping_epoch,
        action: shared::fault_ipc::FaultReplyAction::Cancel,
    };
    let decoded =
        shared::fault_ipc::FaultReplyRequest::from_words(request.to_words().unwrap()).unwrap();
    assert_eq!(decoded, request);
    assert!(authority
        .authenticated_reply_context(
            route.pager,
            route.endpoint,
            FaultReplyHandle::from_wire(decoded.reply),
            decoded.expected_mapping_epoch
        )
        .is_err());
    let delivered = receive(&mut authority, id);
    let envelope = delivered.to_wire().unwrap();
    let envelope_bytes = envelope.encode().unwrap();
    assert_eq!(
        shared::fault_ipc::ReceivedFaultEnvelope::decode(&envelope_bytes).unwrap(),
        envelope
    );
    let got = authority
        .authenticated_reply_context(
            route.pager,
            route.endpoint,
            FaultReplyHandle::from_wire(decoded.reply),
            decoded.expected_mapping_epoch,
        )
        .unwrap();
    assert_eq!(got, delivered);
    assert!(authority
        .authenticated_reply_context(
            ObjectRef::new(HandleType::Process, 9, 1).unwrap(),
            route.endpoint,
            delivered.reply,
            delivered.mapping_epoch,
        )
        .is_err());
    assert!(authority
        .authenticated_reply_context(
            route.pager,
            ObjectRef::new(HandleType::Endpoint, 9, 1).unwrap(),
            delivered.reply,
            delivered.mapping_epoch,
        )
        .is_err());
    let mut bad_bytes = *reply.as_bytes();
    bad_bytes[16] ^= 1;
    let bad = shared::fault_ipc::FaultReplyCapability::from_bytes(bad_bytes).unwrap();
    assert!(authority
        .authenticated_reply_context(
            route.pager,
            route.endpoint,
            FaultReplyHandle::from_wire(bad),
            decoded.expected_mapping_epoch
        )
        .is_err());
    assert!(authority
        .authenticated_reply_context(
            route.pager,
            route.endpoint,
            delivered.reply,
            delivered.mapping_epoch + 1
        )
        .is_err());
}

#[test]
fn delivery_available_excludes_only_selected_fault_and_preserves_other_source() {
    let mut authority = registered();
    bind(&mut authority, 0);
    bind(&mut authority, 1);
    let first = capture_bound(&mut authority, 0, 0x10);
    let second = capture_bound(&mut authority, 1, 0x20);
    let route = binding();
    assert!(authority
        .fault_delivery_available(route.endpoint, route.pager, route.epoch, Some(first))
        .unwrap());
    assert!(authority
        .fault_delivery_available(route.endpoint, route.pager, route.epoch, Some(second))
        .unwrap());
    assert!(authority
        .fault_delivery_available(route.endpoint, route.pager, route.epoch, None)
        .unwrap());
    let received = receive(&mut authority, first);
    assert!(authority
        .fault_delivery_available(route.endpoint, route.pager, route.epoch, None)
        .unwrap());
    authority
        .reply_fault(received.reply, FaultReplyResult::Cancel)
        .unwrap();
    assert!(authority
        .fault_delivery_available(route.endpoint, route.pager, route.epoch, None)
        .unwrap());
}

#[test]
fn prepared_terminal_requires_frozen_domain_and_consumes_exact_pending_record() {
    let mut authority = registered();
    bind(&mut authority, 0);
    let id = capture_bound(&mut authority, 0, 0x55);
    let route = binding();
    let context = receive(&mut authority, id);
    let request = shared::fault_ipc::FaultReplyRequest {
        reply: context.reply.to_wire(),
        expected_mapping_epoch: context.mapping_epoch,
        action: shared::fault_ipc::FaultReplyAction::Reject,
    };
    let prepared = authority
        .preflight_fault_terminal(route.pager, route.endpoint, request)
        .unwrap();
    let held = authority
        .preflight_fault_terminal(route.pager, route.endpoint, request)
        .unwrap();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        authority.commit_fault_terminal_after_freeze(prepared);
    }))
    .is_err());
    assert_eq!(authority.address_space_pending(space()), Ok(1));
    // install_initial_fixture publishes the original owner in slot 3. D90 must freeze the
    // complete thread set, including that retained owner and the faulting sibling.
    let (phase, pending, digest) = authority
        .preflight_d90_exit_freeze(
            process(),
            life(),
            space(),
            origin(),
            &[thread(0), thread(3)],
        )
        .unwrap();
    authority.commit_d90_exit_freeze(
        process(),
        life(),
        space(),
        origin(),
        &[thread(0), thread(3)],
        phase,
        pending,
        digest,
    );
    authority.commit_fault_terminal_after_freeze(held);
    assert_eq!(authority.address_space_pending(space()), Ok(0));
    assert!(matches!(
        authority.threads[0],
        FaultWaitSlot::Terminal {
            outcome: FaultReplyOutcome::Rejected(MemoryViolationReason::PagerRejected),
            ..
        }
    ));
    assert!(matches!(
        authority.preflight_fault_terminal(route.pager, route.endpoint, request),
        Err(KernelStatus::AlreadyCompleted)
    ));
}
