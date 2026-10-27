//! Synthetic Receive observations test the provider's local policy, not kernel provenance.
//! Request bodies are decoded separately after authorization in the actual provider loop.
use shared::kernel_abi::{
    AbsoluteDeadline, OperationId, ReceivedCallerIdentity, ReceivedInvocationEnvelope,
    ReceivedIssuerKind, ReceivedSubjectKind,
};
use shared::raw_store::RawStoreDomainId;
use shared::raw_store_service::{
    authorize_raw_store_boot_request, raw_store_boot_domain_bindings_are_canonical,
    raw_store_boot_operation_mask, RawStoreBootDomainBinding, RAW_STORE_OPERATION_ABORT_OBJECT_PUT,
    RAW_STORE_OPERATION_BEGIN_OBJECT_PUT, RAW_STORE_OPERATION_COMMIT_OBJECT_PUT,
    RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF, RAW_STORE_OPERATION_DESCRIBE_CAPACITY,
    RAW_STORE_OPERATION_DESCRIBE_SESSION, RAW_STORE_OPERATION_READ_OBJECT_RANGE,
    RAW_STORE_OPERATION_READ_REF, RAW_STORE_OPERATION_RELEASE_OBJECT,
    RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK, RAW_STORE_SERVICE_INTERFACE_REVISION,
    RAW_STORE_SERVICE_OPERATIONS,
};
use shared::system_boot::IDENTITY_RAW_READ_OPERATIONS;

const GENERATION: u64 = 41;
const WORKSPACE: u64 = 73;
const IDENTITY_ROLE: u64 = 1;
const OTHER_ROLE: u64 = 2;

fn domain(raw: u64) -> RawStoreDomainId {
    RawStoreDomainId::new(raw).unwrap()
}

fn caller(role: u64) -> ReceivedCallerIdentity {
    ReceivedCallerIdentity {
        process_slot: 11,
        process_generation: 12,
        subject_kind: ReceivedSubjectKind::BootRoot,
        issuer_kind: ReceivedIssuerKind::BootServiceSet,
        workspace_generation: 13,
        subject_primary: GENERATION,
        subject_role: role,
        workspace_id: WORKSPACE,
        package_instance_id: 14,
        issuer_revision: GENERATION,
    }
}

fn envelope(operation: OperationId, role: u64) -> ReceivedInvocationEnvelope {
    let identity = caller(role);
    ReceivedInvocationEnvelope {
        expects_reply: true,
        delegated: false,
        interface_revision: RAW_STORE_SERVICE_INTERFACE_REVISION,
        operation,
        inline_count: 0,
        descriptor_word_count: 0,
        attachment_count: 0,
        delegation_depth: 0,
        deadline: AbsoluteDeadline::new(100, 1),
        call_slot: 21,
        call_generation: 22,
        audit_trace_epoch: 23,
        audit_trace_sequence: 24,
        // Synthetic endpoint identity: authorization must not infer a real endpoint from it.
        endpoint_slot: 31,
        endpoint_generation: 32,
        endpoint_epoch: 33,
        origin: identity,
        current_sender: identity,
        inline_words: [0; 2],
        descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize],
        attachments: [shared::kernel_abi::RawHandle::INVALID; 8],
    }
}

fn bindings() -> [RawStoreBootDomainBinding; 2] {
    [
        RawStoreBootDomainBinding {
            root_role_id: IDENTITY_ROLE,
            domain: domain(101),
            operation_mask: raw_store_boot_operation_mask(&IDENTITY_RAW_READ_OPERATIONS).unwrap(),
        },
        RawStoreBootDomainBinding {
            root_role_id: OTHER_ROLE,
            domain: domain(202),
            operation_mask: raw_store_boot_operation_mask(&RAW_STORE_SERVICE_OPERATIONS).unwrap(),
        },
    ]
}

#[test]
fn identity_raw_read_operations_are_allowed_and_every_other_operation_is_denied() {
    let policy = bindings();
    for operation in IDENTITY_RAW_READ_OPERATIONS {
        assert_eq!(
            authorize_raw_store_boot_request(
                envelope(operation, IDENTITY_ROLE),
                GENERATION,
                WORKSPACE,
                &policy
            ),
            Some(domain(101))
        );
    }
    for operation in RAW_STORE_SERVICE_OPERATIONS {
        if !IDENTITY_RAW_READ_OPERATIONS.contains(&operation) {
            assert_eq!(
                authorize_raw_store_boot_request(
                    envelope(operation, IDENTITY_ROLE),
                    GENERATION,
                    WORKSPACE,
                    &policy
                ),
                None,
                "role 1 must not authorize operation {}",
                operation.0
            );
        }
    }
    for operation in RAW_STORE_SERVICE_OPERATIONS {
        assert_eq!(
            authorize_raw_store_boot_request(
                envelope(operation, OTHER_ROLE),
                GENERATION,
                WORKSPACE,
                &policy
            ),
            Some(domain(202))
        );
    }
}

#[test]
fn boot_identity_and_direct_sender_context_are_required() {
    let policy = bindings();
    let operation = RAW_STORE_OPERATION_DESCRIBE_SESSION;

    for (label, request) in [
        ("generation", {
            let mut request = envelope(operation, IDENTITY_ROLE);
            request.origin.subject_primary += 1;
            request.origin.issuer_revision += 1;
            request.current_sender = request.origin;
            request
        }),
        ("workspace", {
            let mut request = envelope(operation, IDENTITY_ROLE);
            request.origin.workspace_id += 1;
            request.current_sender.workspace_id += 1;
            request
        }),
        ("subject kind", {
            let mut request = envelope(operation, IDENTITY_ROLE);
            request.origin.subject_kind = ReceivedSubjectKind::User;
            request.origin.issuer_kind = ReceivedIssuerKind::Assembler;
            request.origin.subject_role = 0;
            request.current_sender = request.origin;
            request
        }),
        ("delegated", {
            let mut request = envelope(operation, IDENTITY_ROLE);
            request.delegated = true;
            request.delegation_depth = 1;
            request
        }),
        ("origin drift", {
            let mut request = envelope(operation, IDENTITY_ROLE);
            request.origin.process_slot += 1;
            request
        }),
        ("sender drift", {
            let mut request = envelope(operation, IDENTITY_ROLE);
            request.current_sender.process_slot += 1;
            request
        }),
    ] {
        assert!(request.is_well_formed(), "{label}");
        assert_eq!(
            authorize_raw_store_boot_request(request, GENERATION, WORKSPACE, &policy),
            None,
            "{} must be rejected",
            label
        );
    }
    assert_eq!(
        authorize_raw_store_boot_request(
            envelope(operation, IDENTITY_ROLE),
            GENERATION + 1,
            WORKSPACE,
            &policy,
        ),
        None,
        "stale active boot generation must be rejected"
    );
    assert_eq!(
        authorize_raw_store_boot_request(
            envelope(operation, IDENTITY_ROLE),
            GENERATION,
            WORKSPACE + 1,
            &policy,
        ),
        None,
        "wrong system workspace must be rejected"
    );
    let mut no_reply = envelope(operation, IDENTITY_ROLE);
    no_reply.expects_reply = false;
    assert!(no_reply.is_well_formed());
    assert_eq!(
        authorize_raw_store_boot_request(no_reply, GENERATION, WORKSPACE, &policy),
        None
    );
    let mut malformed = envelope(operation, IDENTITY_ROLE);
    malformed.endpoint_generation = 0;
    assert_eq!(
        authorize_raw_store_boot_request(malformed, GENERATION, WORKSPACE, &policy),
        None,
        "malformed receive envelope must be rejected"
    );
}

#[test]
fn noncanonical_bindings_are_rejected_before_authorization() {
    let valid = bindings();
    assert!(raw_store_boot_domain_bindings_are_canonical(&valid));
    let maximum: [RawStoreBootDomainBinding; 17] =
        core::array::from_fn(|index| RawStoreBootDomainBinding {
            root_role_id: index as u64 + 1,
            domain: domain(index as u64 + 1),
            operation_mask: raw_store_boot_operation_mask(&IDENTITY_RAW_READ_OPERATIONS).unwrap(),
        });
    assert!(raw_store_boot_domain_bindings_are_canonical(&maximum[..16]));
    assert!(!raw_store_boot_domain_bindings_are_canonical(&maximum));

    let cases = [
        [
            RawStoreBootDomainBinding {
                root_role_id: 0,
                ..valid[0]
            },
            valid[1],
        ],
        [valid[1], valid[0]],
        [
            RawStoreBootDomainBinding {
                operation_mask: 0,
                ..valid[0]
            },
            valid[1],
        ],
        [
            RawStoreBootDomainBinding {
                operation_mask: 1 << 12,
                ..valid[0]
            },
            valid[1],
        ],
        [
            RawStoreBootDomainBinding {
                operation_mask: (1 << 0) | (1 << 12),
                ..valid[0]
            },
            valid[1],
        ],
        [
            valid[0],
            RawStoreBootDomainBinding {
                domain: domain(101),
                ..valid[1]
            },
        ],
        [
            valid[0],
            RawStoreBootDomainBinding {
                root_role_id: IDENTITY_ROLE,
                ..valid[1]
            },
        ],
    ];

    for invalid in cases {
        assert!(!raw_store_boot_domain_bindings_are_canonical(&invalid));
        assert_eq!(
            authorize_raw_store_boot_request(
                envelope(RAW_STORE_OPERATION_DESCRIBE_SESSION, IDENTITY_ROLE),
                GENERATION,
                WORKSPACE,
                &invalid,
            ),
            None
        );
    }
}

#[test]
fn raw_store_operation_masks_reject_noncanonical_operation_lists() {
    assert_eq!(raw_store_boot_operation_mask(&[]), None);
    assert_eq!(
        raw_store_boot_operation_mask(&[OperationId(2), OperationId(1)]),
        None
    );
    assert_eq!(
        raw_store_boot_operation_mask(&[OperationId(1), OperationId(1)]),
        None
    );
    assert_eq!(raw_store_boot_operation_mask(&[OperationId(0)]), None);
    assert_eq!(raw_store_boot_operation_mask(&[OperationId(13)]), None);
    assert_eq!(raw_store_boot_operation_mask(&[OperationId(99)]), None);
    assert_eq!(
        raw_store_boot_operation_mask(&[OperationId(u32::MAX)]),
        None
    );
    assert_eq!(
        raw_store_boot_operation_mask(&RAW_STORE_SERVICE_OPERATIONS),
        Some(0x0fff)
    );
}

#[test]
fn all_raw_operations_are_explicitly_known() {
    assert_eq!(
        RAW_STORE_SERVICE_OPERATIONS,
        [
            RAW_STORE_OPERATION_DESCRIBE_SESSION,
            RAW_STORE_OPERATION_READ_OBJECT_RANGE,
            RAW_STORE_OPERATION_READ_REF,
            RAW_STORE_OPERATION_DESCRIBE_CAPACITY,
            RAW_STORE_OPERATION_BEGIN_OBJECT_PUT,
            RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK,
            RAW_STORE_OPERATION_COMMIT_OBJECT_PUT,
            RAW_STORE_OPERATION_ABORT_OBJECT_PUT,
            RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF,
            RAW_STORE_OPERATION_RELEASE_OBJECT,
            shared::raw_store_service::RAW_STORE_OPERATION_PROBE_READY,
            shared::raw_store_service::RAW_STORE_OPERATION_DESCRIBE_PHYSICAL_HEADROOM,
        ]
    );
    let policy = bindings();
    for operation in [OperationId(0), OperationId(13), OperationId(u32::MAX)] {
        assert_eq!(
            authorize_raw_store_boot_request(
                envelope(operation, OTHER_ROLE),
                GENERATION,
                WORKSPACE,
                &policy
            ),
            None
        );
    }
    assert_eq!(
        authorize_raw_store_boot_request(
            envelope(RAW_STORE_OPERATION_READ_REF, 9),
            GENERATION,
            WORKSPACE,
            &policy
        ),
        None
    );
}
