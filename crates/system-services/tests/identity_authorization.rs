use scriptos_system_services::identity_recovery::{self, Error};
#[path = "support/identity_receive.rs"]
mod identity_receive;
use identity_receive::{envelope, policy};
use shared::kernel_abi::*;
use shared::{identity_creation as creation, identity_service as service};

const STORE: [u8; 32] = [0x51; 32];

fn request(query: service::Query) -> service::Request {
    service::Request {
        query,
        buffer_offset: 11,
        buffer: RawHandle::new(1, 1, HandleType::Buffer).unwrap(),
    }
}

fn invoke(
    request: service::Request,
    role: u64,
    head: Option<[u8; 32]>,
    entries: &[creation::HistoryEntry<'_>],
    output: &mut [u8],
) -> Result<service::Reply, Error> {
    identity_recovery::reply_to_received_request(
        policy(),
        envelope(request, role),
        STORE,
        head,
        entries,
        0,
        output,
    )
}

#[test]
fn credential_can_describe_and_resolve_while_assembler_can_only_describe() {
    let describe = request(service::Query::DescribeRecovery);
    let resolve = request(service::Query::ResolveCreation { event: [7; 32] });
    let mut output = [0xa5; service::MAX_OBSERVATION_BYTES];

    assert!(invoke(describe, 10, None, &[], &mut output).is_ok());
    let reply =
        identity_receive::serve_as_credential(describe, STORE, None, &[], 0, &mut output).unwrap();
    assert_eq!(reply.status(), service::Status::Success);
    assert_eq!(
        invoke(resolve, 10, None, &[], &mut output)
            .unwrap()
            .status(),
        service::Status::NotFound
    );
    assert!(invoke(describe, 11, None, &[], &mut output).is_ok());
    assert_eq!(
        invoke(resolve, 11, None, &[], &mut output),
        Err(Error::NotAuthorized)
    );
    assert_eq!(
        invoke(describe, 12, None, &[], &mut output),
        Err(Error::NotAuthorized)
    );
}

#[test]
fn caller_policy_rejects_zero_alias_and_own_root_roles() {
    let context = ProcessBootContextObservation::new(7, 9, 1).unwrap();
    for (credential, assembler) in [(0, 11), (10, 0), (10, 10), (9, 11), (10, 9)] {
        assert_eq!(
            identity_recovery::CallerPolicy::new(context, credential, assembler),
            Err(Error::InvalidCallerPolicy)
        );
    }
}

#[test]
fn stale_or_different_caller_context_is_not_authorized() {
    let request = request(service::Query::DescribeRecovery);
    let mut output = [0xa5; service::MAX_OBSERVATION_BYTES];
    let mutations: [fn(&mut ReceivedInvocationEnvelope); 6] = [
        |e: &mut ReceivedInvocationEnvelope| {
            e.origin.subject_primary = 8;
            e.origin.issuer_revision = 8;
            e.current_sender = e.origin;
        },
        |e: &mut ReceivedInvocationEnvelope| {
            e.origin.subject_primary = 6;
            e.origin.issuer_revision = 6;
            e.current_sender = e.origin;
        },
        |e: &mut ReceivedInvocationEnvelope| {
            e.origin.workspace_id = 2;
            e.current_sender = e.origin;
        },
        |e: &mut ReceivedInvocationEnvelope| {
            e.origin.subject_kind = ReceivedSubjectKind::User;
            e.origin.issuer_kind = ReceivedIssuerKind::Assembler;
            e.origin.subject_role = 0;
            e.current_sender = e.origin;
        },
        |e: &mut ReceivedInvocationEnvelope| {
            e.delegated = true;
            e.delegation_depth = 1;
        },
        |e: &mut ReceivedInvocationEnvelope| e.current_sender.package_instance_id = 999,
    ];
    for mutate in mutations {
        let mut envelope = envelope(request, 10);
        mutate(&mut envelope);
        assert!(envelope.is_well_formed());
        assert_eq!(
            identity_recovery::reply_to_received_request(
                policy(),
                envelope,
                STORE,
                None,
                &[],
                0,
                &mut output,
            ),
            Err(Error::NotAuthorized)
        );
        assert!(output.iter().all(|byte| *byte == 0xa5));
    }
}

#[test]
fn unauthorized_requests_are_rejected_before_history_and_output_checks() {
    let request = request(service::Query::DescribeRecovery);
    let mut output = [0xa5; 1];
    let mut unauthorized = envelope(request, 12);
    assert_eq!(
        identity_recovery::reply_to_received_request(
            policy(),
            unauthorized,
            STORE,
            Some([9; 32]),
            &[],
            0,
            &mut output,
        ),
        Err(Error::NotAuthorized)
    );
    assert!(output.iter().all(|byte| *byte == 0xa5));

    let forbidden_lookup = service::Request {
        query: service::Query::ResolveCreation { event: [7; 32] },
        ..request
    };
    assert_eq!(
        invoke(forbidden_lookup, 11, Some([9; 32]), &[], &mut output),
        Err(Error::NotAuthorized)
    );
    assert!(output.iter().all(|byte| *byte == 0xa5));

    unauthorized = envelope(request, 12);
    unauthorized.descriptor_word_count = 5;
    assert_eq!(
        identity_recovery::reply_to_received_request(
            policy(),
            unauthorized,
            STORE,
            Some([9; 32]),
            &[],
            0,
            &mut output,
        ),
        Err(Error::NotAuthorized)
    );

    let authorized = envelope(request, 10);
    assert_eq!(
        identity_recovery::reply_to_received_request(
            policy(),
            authorized,
            STORE,
            Some([9; 32]),
            &[],
            0,
            &mut output,
        ),
        Err(Error::History(creation::Error::Incomplete))
    );
    assert!(output.iter().all(|byte| *byte == 0xa5));
}

#[test]
fn caller_roles_and_context_follow_the_machine_binding() {
    let policy = identity_recovery::CallerPolicy::new(
        ProcessBootContextObservation::new(8, 90, 2).unwrap(),
        100,
        101,
    )
    .unwrap();
    for query in [
        service::Query::DescribeRecovery,
        service::Query::ResolveCreation { event: [7; 32] },
    ] {
        let request = request(query);
        for role in [1, 9, 10, 11, 90, 100, 101] {
            let mut received = envelope(request, role);
            received.origin.subject_primary = 8;
            received.origin.issuer_revision = 8;
            received.origin.workspace_id = 2;
            received.current_sender = received.origin;
            assert!(received.is_well_formed());
            let allowed = role == 100 || (role == 101 && query == service::Query::DescribeRecovery);
            assert_eq!(
                policy.authorize(received),
                if allowed {
                    Ok(request)
                } else {
                    Err(Error::NotAuthorized)
                }
            );
        }
    }
}

#[test]
fn malformed_identity_is_rejected_as_shape_before_authorization() {
    let request = request(service::Query::DescribeRecovery);
    for mutate in [
        (|e: &mut ReceivedInvocationEnvelope| e.origin.issuer_revision = 8)
            as fn(&mut ReceivedInvocationEnvelope),
        |e| e.origin.process_generation = 0,
        |e| e.origin.workspace_generation = 0,
        |e| e.endpoint_epoch = 0,
    ] {
        let mut received = envelope(request, 10);
        mutate(&mut received);
        received.current_sender = received.origin;
        assert!(!received.is_well_formed());
        assert_eq!(
            policy().authorize(received),
            Err(Error::Protocol(service::Error::Shape))
        );
    }
}

#[test]
fn structurally_valid_but_wrong_request_shape_is_a_protocol_error() {
    let request = request(service::Query::DescribeRecovery);
    let mut malformed = envelope(request, 10);
    malformed.descriptor_word_count = 5;
    malformed.descriptor_words[1..5].fill(0);
    let mut output = [0xa5; service::MAX_OBSERVATION_BYTES];
    assert_eq!(
        identity_recovery::reply_to_received_request(
            policy(),
            malformed,
            STORE,
            None,
            &[],
            0,
            &mut output,
        ),
        Err(Error::Protocol(service::Error::Shape))
    );
    assert!(output.iter().all(|byte| *byte == 0xa5));
}
