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
        identity_receive::source(role),
        STORE,
        head,
        entries,
        0,
        output,
    )
}

#[test]
fn only_checked_service_client_source_is_authorized() {
    let describe = request(service::Query::DescribeRecovery);
    let resolve = request(service::Query::ResolveCreation { event: [7; 32] });
    let mut output = [0xa5; service::MAX_OBSERVATION_BYTES];

    assert!(invoke(describe, 10, None, &[], &mut output).is_ok());
    assert_eq!(
        invoke(resolve, 10, None, &[], &mut output)
            .unwrap()
            .status(),
        service::Status::NotFound
    );
    assert_eq!(
        invoke(describe, 11, None, &[], &mut output),
        Err(Error::NotAuthorized)
    );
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
fn caller_policy_requires_a_checked_client_edge() {
    let bindings =
        shared::service_bindings::ServiceBindings::parse(&identity_receive::BINDINGS_BYTES)
            .unwrap();
    assert_eq!(
        identity_recovery::CallerPolicy::new(bindings, 4),
        Err(Error::InvalidCallerPolicy)
    );
}

#[test]
fn wrong_sender_subject_or_delegation_is_not_authorized() {
    let req = request(service::Query::DescribeRecovery);
    let mutations: [fn(&mut ReceivedInvocationEnvelope); 4] = [
        |e| {
            e.origin.subject_kind = ReceivedSubjectKind::User;
            e.origin.subject_role = 0;
            e.current_sender = e.origin;
        },
        |e| {
            e.origin.subject_kind = ReceivedSubjectKind::BootRoot;
            e.origin.issuer_kind = ReceivedIssuerKind::BootServiceSet;
            e.current_sender = e.origin;
        },
        |e| {
            e.delegated = true;
            e.delegation_depth = 1;
        },
        |e| {
            e.current_sender.subject_role += 1;
            e.current_sender.package_instance_id += 1;
        },
    ];
    for mutate in mutations {
        let mut received = envelope(req, 10);
        mutate(&mut received);
        assert!(received.is_well_formed());
        assert_eq!(
            identity_recovery::reply_to_received_request(
                policy(),
                received,
                identity_receive::source(10),
                STORE,
                None,
                &[],
                0,
                &mut [0xa5; service::MAX_OBSERVATION_BYTES],
            ),
            Err(Error::NotAuthorized),
        );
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
            identity_receive::source(12),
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
            identity_receive::source(12),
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
            identity_receive::source(10),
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
fn caller_source_must_match_the_checked_edge() {
    let req = request(service::Query::DescribeRecovery);
    let valid = envelope(req, 10);
    assert_eq!(
        policy().authorize(valid, identity_receive::source(10)),
        Ok(req)
    );
    assert_eq!(
        policy().authorize(valid, identity_receive::source(11)),
        Err(Error::NotAuthorized)
    );
    assert_eq!(
        policy().authorize(valid, identity_receive::source(100)),
        Err(Error::NotAuthorized)
    );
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
            policy().authorize(received, identity_receive::source(10)),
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
            identity_receive::source(10),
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
