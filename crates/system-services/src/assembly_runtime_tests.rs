extern crate std;

use super::*;
use shared::{native_assembly::RecordInput, raw_store::raw_store_object_id};
use std::{vec, vec::Vec};

const STORE: [u8; 32] = [0x73; 32];
const HEAD_SEQUENCE: u64 = 100;

// The source comes from the original fully checked production SYSTEM fixture. Publication
// rows and the reader below are synthetic byte facts, not actual Package or RawStore grants.
fn fixture() -> (u64, Vec<u8>, Vec<NodePublication>) {
    let original = packaging::boot_native_source::qemu_system_source_fixture().unwrap();
    let source = original.bytes().to_vec();
    let parsed = WorkspaceSelectionProjection::parse(&source).unwrap();
    let mut publications = Vec::new();
    for index in 0..parsed.forest().node_count() {
        let revision = parsed.forest().node(index).unwrap().revision();
        if !publications
            .iter()
            .any(|p: &NodePublication| p.revision == revision)
        {
            publications.push(NodePublication {
                revision,
                winner_record_id: [index as u8 + 1; 32],
                ref_sequence: index as u64 + 1,
            });
        }
    }
    publications.sort_unstable_by_key(|p| p.revision);
    (original.selection().workspace(), source, publications)
}

fn record(workspace: u64, source: &[u8], publications: &[NodePublication]) -> Vec<u8> {
    let mut bytes = vec![0; native_assembly::MAX_BYTES];
    let length = native_assembly::encode(
        RecordInput {
            store_id: STORE,
            workspace,
            source_object_id: raw_store_object_id(source),
            source_bytes: source.len() as u64,
            publications,
        },
        &mut bytes,
    )
    .unwrap();
    bytes.truncate(length);
    bytes
}

fn read(bytes: &[u8], destination: &mut [u8]) -> (u64, usize) {
    let copied = bytes.len().min(destination.len());
    destination[..copied].copy_from_slice(&bytes[..copied]);
    (bytes.len() as u64, copied)
}

#[test]
fn valid_head_reads_only_its_exact_record_and_source_then_compares_publications() {
    let (workspace, source, publications) = fixture();
    let bytes = record(workspace, &source, &publications);
    let object_id = raw_store_object_id(&bytes);
    let source_id = raw_store_object_id(&source);
    let mut record_destination = vec![0xa5; native_assembly::MAX_BYTES];
    let mut source_destination = vec![0xa5; source.len() + 1];
    let mut calls = Vec::new();
    let recovered = recover(
        STORE,
        workspace,
        STORE,
        200,
        Ok::<_, ()>(Some((object_id, HEAD_SEQUENCE))),
        &mut record_destination,
        &mut source_destination,
        |id, destination| {
            calls.push(id);
            Ok(read(
                if id == object_id {
                    &bytes
                } else {
                    assert_eq!(id, source_id);
                    &source
                },
                destination,
            ))
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(calls, [object_id, source_id]);
    assert_eq!(recovered.object_id, object_id);
    assert_eq!(recovered.ref_sequence, HEAD_SEQUENCE);
    assert_eq!(recovered.source, source);
    assert_eq!(recovered.selection.owner().workspace, workspace);
    // Catalog order is independent of source and record order; unselected catalog entries
    // may exist, but every observation of a selected revision must match exactly.
    let mut observed = publications.clone();
    observed.reverse();
    observed.push(publications[0]);
    observed.push(NodePublication {
        revision: [0x91; 32],
        winner_record_id: [0x92; 32],
        ref_sequence: 9,
    });
    assert_eq!(check_publications(&recovered, STORE, &observed), Ok(()));
    assert_eq!(
        check_publications(&recovered, [0x74; 32], &observed),
        Err(Error::Input)
    );
    assert_eq!(
        check_publications(&recovered, STORE, &[]),
        Err(Error::Publication)
    );
    let last = observed.len() - 2;
    observed[last].winner_record_id[0] ^= 1;
    assert_eq!(
        check_publications(&recovered, STORE, &observed),
        Err(Error::Publication)
    );
    observed[last] = publications[0];
    observed[last].ref_sequence += 1;
    assert_eq!(
        check_publications(&recovered, STORE, &observed),
        Err(Error::Publication)
    );
    drop(recovered);
    assert_eq!(source_destination[source.len()], 0xa5);
}

#[test]
fn verified_absence_neither_reads_nor_requires_destination_capacity() {
    let mut record = [0xa5];
    let mut source = [0x5a];
    let value = recover(
        STORE,
        1,
        STORE,
        1,
        Ok::<_, ()>(None),
        &mut record,
        &mut source,
        |_, _| panic!("absent Head must not read"),
    );
    assert!(matches!(value, Ok(None)));
    assert_eq!(record, [0xa5]);
    assert_eq!(source, [0x5a]);
}

#[test]
fn invalid_scope_or_ref_stops_before_any_object_read() {
    for (expected, workspace, store, anchor, head) in [
        ([0; 32], 1, STORE, 100, None),
        (STORE, 0, STORE, 100, None),
        (STORE, 1, [0x74; 32], 100, None),
        (STORE, 1, STORE, 0, None),
        (STORE, 1, STORE, u64::MAX, None),
        (STORE, 1, STORE, 100, Some(([0; 32], 1))),
        (STORE, 1, STORE, 100, Some(([1; 32], 0))),
        (STORE, 1, STORE, 100, Some(([1; 32], u64::MAX))),
        (STORE, 1, STORE, 100, Some(([1; 32], 101))),
    ] {
        assert!(matches!(
            recover(
                expected,
                workspace,
                store,
                anchor,
                Ok::<_, ()>(head),
                &mut [],
                &mut [],
                |_, _| panic!("invalid scope must not read")
            ),
            Err(Error::Input)
        ));
    }
    assert!(matches!(
        recover(
            STORE,
            1,
            STORE,
            1,
            Err::<Option<([u8; 32], u64)>, _>("head read"),
            &mut [],
            &mut [],
            |_, _| panic!()
        ),
        Err(Error::Read("head read"))
    ));
}

#[test]
fn record_identity_scope_and_publication_boundary_fail_before_source_read() {
    let (workspace, source, publications) = fixture();
    for mutation in 0..4 {
        let mut rows = publications.clone();
        if mutation == 3 {
            rows[0].ref_sequence = HEAD_SEQUENCE + 1;
        }
        let mut bytes = record(workspace, &source, &rows);
        if mutation == 1 {
            bytes[16] ^= 1;
        }
        if mutation == 2 {
            bytes[48..56].copy_from_slice(&(workspace + 1).to_le_bytes());
        }
        let id = if mutation == 0 {
            [0x51; 32]
        } else {
            raw_store_object_id(&bytes)
        };
        let mut destination = vec![0; native_assembly::MAX_BYTES];
        let mut source_destination = vec![0; source.len()];
        let mut calls = 0;
        let result = recover(
            STORE,
            workspace,
            STORE,
            200,
            Ok::<_, ()>(Some((id, HEAD_SEQUENCE))),
            &mut destination,
            &mut source_destination,
            |_, output| {
                calls += 1;
                assert_eq!(calls, 1);
                Ok(read(&bytes, output))
            },
        );
        assert!(if mutation == 3 {
            matches!(result, Err(Error::Publication))
        } else {
            matches!(result, Err(Error::Identity))
        });
        assert_eq!(calls, 1);
    }
}

#[test]
fn read_failures_and_partial_copies_are_not_recovered_heads() {
    let (workspace, source, publications) = fixture();
    let bytes = record(workspace, &source, &publications);
    let id = raw_store_object_id(&bytes);
    for failing_call in [1, 2] {
        for partial in [false, true] {
            let mut record_destination = vec![0; native_assembly::MAX_BYTES];
            let mut source_destination = vec![0; source.len()];
            let mut calls = 0;
            let result = recover(
                STORE,
                workspace,
                STORE,
                200,
                Ok(Some((id, HEAD_SEQUENCE))),
                &mut record_destination,
                &mut source_destination,
                |_, output| {
                    calls += 1;
                    let input = if calls == 1 { &bytes } else { &source };
                    if calls == failing_call {
                        if !partial {
                            return Err("read failed");
                        }
                        let (total, copied) = read(input, output);
                        return Ok((total, copied - 1));
                    }
                    Ok(read(input, output))
                },
            );
            assert!(if partial {
                matches!(result, Err(Error::Length))
            } else {
                matches!(result, Err(Error::Read("read failed")))
            });
            assert_eq!(calls, failing_call);
        }
    }
}

#[test]
fn correctly_rehashed_record_cannot_hide_source_corruption_wrong_owner_or_coverage() {
    let (workspace, source, publications) = fixture();
    for mutation in 0..5 {
        let mut input = source.clone();
        let mut rows = publications.clone();
        if mutation == 1 {
            input[8..16].copy_from_slice(&(workspace + 1).to_le_bytes());
        }
        if mutation == 2 {
            input.push(0);
        }
        if mutation == 3 {
            rows.pop();
        }
        if mutation == 4 {
            rows.push(NodePublication {
                revision: [0x93; 32],
                winner_record_id: [0x94; 32],
                ref_sequence: 1,
            });
            rows.sort_unstable_by_key(|p| p.revision);
        }
        let bytes = record(
            workspace,
            if mutation == 0 { &source } else { &input },
            &rows,
        );
        if mutation == 0 {
            input[0] ^= 1;
        }
        let id = raw_store_object_id(&bytes);
        let mut record_destination = vec![0; native_assembly::MAX_BYTES];
        let mut source_destination = vec![0; input.len()];
        let result = recover(
            STORE,
            workspace,
            STORE,
            200,
            Ok::<_, ()>(Some((id, HEAD_SEQUENCE))),
            &mut record_destination,
            &mut source_destination,
            |object, output| Ok(read(if object == id { &bytes } else { &input }, output)),
        );
        assert!(match mutation {
            0 => matches!(result, Err(Error::Record(native_assembly::Error::Source))),
            1 => matches!(result, Err(Error::Identity)),
            2 => matches!(result, Err(Error::Selection)),
            _ => matches!(result, Err(Error::Publication)),
        });
    }
}
