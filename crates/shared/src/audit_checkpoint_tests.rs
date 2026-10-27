extern crate std;
use super::*;
use crate::kernel_abi::*;
use std::{vec, vec::Vec};

fn record(sequence: u64) -> [u8; INVOCATION_AUDIT_RECORD_BYTES] {
    let caller = ReceivedCallerIdentity {
        process_slot: 1,
        process_generation: 1,
        subject_kind: ReceivedSubjectKind::BootRoot,
        issuer_kind: ReceivedIssuerKind::BootServiceSet,
        workspace_generation: 1,
        subject_primary: 7,
        subject_role: 3,
        workspace_id: 1,
        package_instance_id: 2,
        issuer_revision: 7,
    };
    let event = InvocationAuditRecord {
        event_clock_epoch: 1,
        event_sequence: sequence,
        call_slot: 1,
        call_generation: 1,
        origin: caller,
        current_sender: caller,
        caller_table_digest: [1; 32],
        invocation_grant_digest: [2; 32],
        delegation_depth: 0,
        delegation_limit: 0,
        parent_call: None,
        delegation_chain_digest: [3; 32],
        charge_owner: caller,
        reservation_cpu_ticks: 1,
        reservation_resident_pages: 0,
        reservation_io_bytes: 0,
        reservation_io_queue_entries: 0,
        audit_trace_clock_epoch: 1,
        audit_trace_sequence: sequence,
        context_deadline: AbsoluteDeadline::new(1, 100),
        revocation_authority: 0,
        revocation_epoch: 0,
        provider: caller,
        endpoint_kind: HandleType::Endpoint,
        endpoint_slot: 4,
        endpoint_generation: 1,
        endpoint_epoch: 1,
        provider_package_instance_id: [2, 0],
        provider_workspace_id: [1, 0],
        interface_id: [1, 2],
        interface_revision: 1,
        operation_id: 2,
        operation_set_id: 3,
        invocation_policy_id: 4,
        policy_set_digest: [4; 32],
        operation_units: 1,
        mode: InvokeMode::Start,
        request_attachment_count: 0,
        result_attachment_count: 0,
        received_at: None,
        dispatched_at: AbsoluteDeadline::new(1, 1),
        terminal_at: AbsoluteDeadline::new(1, 2),
        transport: KernelStatus::Success,
        provider_status: 0,
    };
    let mut bytes = [0; INVOCATION_AUDIT_RECORD_BYTES];
    event.encode_into(&mut bytes).unwrap();
    bytes
}

fn header(delivered: u32, withdrawn: u32) -> Header {
    Header {
        stream: Stream {
            store_id: [0x53; 32],
            domain: 5,
            workspace: 1,
            audit_role: 1,
            boot_generation: 7,
            raw_session_sequence: 11,
        },
        previous: Some(([0x25; 32], 19)),
        base_cut: 100,
        cut: 100 + u64::from(delivered) + u64::from(withdrawn),
        delivered,
        withdrawn,
    }
}

fn encode(header: Header, records: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0; HEADER_BYTES + records.len()];
    let (prefix, output) = bytes.split_at_mut(HEADER_BYTES);
    output.copy_from_slice(records);
    header
        .encode_into(prefix.try_into().unwrap(), output)
        .unwrap();
    bytes
}

#[test]
fn independent_layout_keeps_withdrawn_holes_and_original_records() {
    let records: Vec<u8> = [record(101), record(103)].concat();
    let h = header(2, 1);
    let bytes = encode(h, &records);
    assert_eq!(&bytes[..8], b"SOSACB01");
    assert_eq!(&bytes[16..48], &[0x53; 32]);
    assert_eq!(&bytes[80..88], &11u64.to_le_bytes());
    assert_eq!(&bytes[88..96], &100u64.to_le_bytes());
    assert_eq!(&bytes[96..104], &103u64.to_le_bytes());
    assert_eq!(&bytes[104..112], &[2, 0, 0, 0, 1, 0, 0, 0]);
    assert_eq!(&bytes[112..144], &[0x25; 32]);
    assert_eq!(&bytes[HEADER_BYTES..], &records);
    let batch = Batch::parse(&bytes).unwrap();
    assert_eq!(batch.header(), h);
    assert_eq!(
        batch.raw_object_id(),
        crate::raw_store::raw_store_object_id(&bytes)
    );
}

#[test]
fn invalid_prefix_or_record_leaves_header_untouched() {
    for records in [
        [record(101), record(101)].concat(),
        [record(103), record(101)].concat(),
        [record(100), record(101)].concat(),
        [record(101), record(104)].concat(),
    ] {
        let mut output = [0xa5; HEADER_BYTES];
        assert_eq!(
            header(2, 1).encode_into(&mut output, &records),
            Err(Error::Prefix)
        );
        assert_eq!(output, [0xa5; HEADER_BYTES]);
    }
    let mut bytes = record(101);
    bytes[12] = 1;
    let mut output = [0xa5; HEADER_BYTES];
    assert_eq!(
        header(1, 0).encode_into(&mut output, &bytes),
        Err(Error::Record)
    );
    assert_eq!(output, [0xa5; HEADER_BYTES]);
}

#[test]
fn audit_batch_uses_raw_object_capacity_and_fits_the_existing_spool() {
    assert_eq!(MAX_RECORDS, 399);
    assert!(MAX_RECORDS < MAX_CLOSED_EVENTS as usize);
    let mut records = Vec::new();
    for sequence in 101..101 + MAX_RECORDS as u64 {
        records.extend_from_slice(&record(sequence));
    }
    let mut output = [0; HEADER_BYTES];
    let length = header(MAX_RECORDS as u32, 0)
        .encode_into(&mut output, &records)
        .unwrap();
    assert_eq!(length, 261_936);
    records.extend_from_slice(&record(101 + MAX_RECORDS as u64));
    assert_eq!(
        header(MAX_RECORDS as u32 + 1, 0).encode_into(&mut output, &records),
        Err(Error::Length)
    );
}

#[test]
fn canonical_absent_head_and_withdrawn_only_prefix_are_valid() {
    let h = Header {
        previous: None,
        ..header(0, 17)
    };
    let bytes = encode(h, &[]);
    assert_eq!(bytes.len(), HEADER_BYTES);
    assert_eq!(Batch::parse(&bytes).unwrap().header(), h);
    for bad in [
        Header { cut: 118, ..h },
        Header {
            cut: 100,
            withdrawn: 0,
            ..h
        },
    ] {
        assert!(bad.encode_into(&mut [0; HEADER_BYTES], &[]).is_err());
    }
}

#[test]
fn rejects_version_reserved_tail_and_half_present_previous_head() {
    let original = encode(header(1, 0), &record(101));
    for index in [0, 8, 10, 12, 152, 191] {
        let mut bad = original.clone();
        bad[index] ^= 1;
        assert!(Batch::parse(&bad).is_err(), "offset {index}");
    }
    for region in [112..144, 144..152, 16..48, 48..56, 80..88] {
        let mut bad = original.clone();
        bad[region].fill(0);
        assert!(Batch::parse(&bad).is_err());
    }
    assert!(Batch::parse(&original[..original.len() - 1]).is_err());
    let mut tail = original;
    tail.push(0);
    assert!(Batch::parse(&tail).is_err());
}

#[test]
fn record_content_and_mount_sequence_are_part_of_exact_raw_identity() {
    let bytes = encode(header(1, 0), &record(101));
    let first = Batch::parse(&bytes).unwrap().raw_object_id();
    let mut record_changed = bytes.clone();
    record_changed[HEADER_BYTES + 152] ^= 1;
    assert_ne!(
        Batch::parse(&record_changed).unwrap().raw_object_id(),
        first
    );
    let mut next_mount = bytes;
    next_mount[80..88].copy_from_slice(&12u64.to_le_bytes());
    assert_ne!(Batch::parse(&next_mount).unwrap().raw_object_id(), first);
}

#[test]
fn incremental_verifier_crosses_page_and_record_boundaries_without_a_second_batch() {
    let records: Vec<_> = (101..118).flat_map(record).collect();
    let bytes = encode(header(17, 3), &records);
    let expected = Batch::parse(&bytes).unwrap().raw_object_id();
    for chunk_bytes in [1, 11, 656, 4096] {
        let mut verifier =
            Verifier::new(bytes[..HEADER_BYTES].try_into().unwrap(), bytes.len()).unwrap();
        for chunk in bytes[HEADER_BYTES..].chunks(chunk_bytes) {
            verifier.push(chunk).unwrap();
        }
        assert_eq!(verifier.finish().unwrap(), (header(17, 3), expected));
    }
}

#[test]
fn failed_or_incomplete_incremental_input_cannot_be_finished_as_valid() {
    let bytes = encode(header(1, 0), &record(101));
    let new = || Verifier::new(bytes[..HEADER_BYTES].try_into().unwrap(), bytes.len()).unwrap();
    let mut incomplete = new();
    incomplete
        .push(&bytes[HEADER_BYTES..bytes.len() - 1])
        .unwrap();
    assert!(incomplete.finish().is_err());
    let mut overflow = new();
    overflow.push(&bytes[HEADER_BYTES..]).unwrap();
    assert!(overflow.push(&[0]).is_err());
    assert!(overflow.finish().is_err());
    let mut bad_payload = record(101);
    bad_payload[12] = 1;
    let mut invalid = new();
    assert_eq!(invalid.push(&bad_payload), Err(Error::Record));
    assert!(invalid.push(&record(101)).is_err());
    assert!(invalid.finish().is_err());
}
