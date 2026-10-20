extern crate std;

use super::*;
use shared::blueprint_selection::encode_configuration;
use shared::native_action::{DeploymentRealm, NativeActionReference, NativeTargetReference};
use std::{vec, vec::Vec};

const STORE: [u8; 32] = [0x55; 32];
const WORKSPACE: u64 = 7;
const ASSEMBLY: [u8; 32] = [0x10; 32];
const SOURCE: [u8; 32] = [0x20; 32];

fn configuration(workspace: u64, revision: u64) -> Vec<u8> {
    let target = NativeTargetReference {
        assembly_object_id: ASSEMBLY,
        action: NativeActionReference {
            source_object_id: SOURCE,
            realm: DeploymentRealm::System,
            name: "loader",
        },
    };
    let mut bytes = vec![0; 1024];
    let len = encode_configuration(
        workspace,
        revision,
        target,
        &[ASSEMBLY, SOURCE],
        b"graph",
        &mut bytes,
    )
    .unwrap();
    bytes.truncate(len);
    bytes
}

fn fixture(last: bool) -> (InitialBlueprintSelectionObjectId, Vec<([u8; 32], Vec<u8>)>) {
    let next = configuration(WORKSPACE, 2);
    let next_id = raw_store_object_id(&next);
    let previous = configuration(WORKSPACE, 1);
    let previous_id = raw_store_object_id(&previous);
    let selection = SelectionRecord {
        store_id: STORE,
        workspace_id: WORKSPACE,
        next_configuration_object_id: next_id,
        last_usable_object_id: last.then_some(previous_id),
    };
    let mut bytes = vec![0; SELECTION_BYTES];
    selection.encode_into(&mut bytes).unwrap();
    let selection_id = raw_store_object_id(&bytes);
    let mut objects = vec![(selection_id, bytes), (next_id, next)];
    if last {
        objects.push((previous_id, previous));
    }
    (
        InitialBlueprintSelectionObjectId::new(selection_id).unwrap(),
        objects,
    )
}

fn recover<'a>(
    locator: InitialBlueprintSelectionObjectId,
    objects: &[([u8; 32], Vec<u8>)],
    scratch: &'a mut [u8],
) -> Result<(InitialBlueprint<'a>, Vec<[u8; 32]>), Error<()>> {
    let mut reads = Vec::new();
    let result = read_initial(
        STORE,
        WORKSPACE,
        locator,
        scratch,
        |id, output| {
            reads.push(id);
            let bytes = &objects.iter().find(|(key, _)| *key == id).ok_or(())?.1;
            if bytes.len() > output.len() {
                return Ok((bytes.len() as u64, 0));
            }
            output[..bytes.len()].copy_from_slice(bytes);
            Ok((bytes.len() as u64, bytes.len()))
        },
        |_| true,
    )?;
    Ok((result, reads))
}

#[test]
fn exact_locator_reads_last_then_next_and_returns_only_next_borrow() {
    let (locator, objects) = fixture(true);
    let mut scratch = vec![0; 1024];
    let (initial, reads) = recover(locator, &objects, &mut scratch).unwrap();
    assert_eq!(reads, [objects[0].0, objects[2].0, objects[1].0]);
    assert_eq!(initial.selection.last_usable_object_id, Some(objects[2].0));
    assert_eq!(initial.configuration.configuration_revision(), 2);
    assert_eq!(initial.configuration.as_bytes(), objects[1].1);
}

#[test]
fn missing_or_replaced_objects_and_cross_workspace_fail_closed() {
    let (locator, objects) = fixture(true);
    let mut scratch = vec![0; 1024];
    assert!(matches!(
        recover(locator, &objects[..2], &mut scratch),
        Err(Error::Read(()))
    ));
    let mut replaced = objects.clone();
    replaced[1].1[24] ^= 1;
    assert!(matches!(
        recover(locator, &replaced, &mut scratch),
        Err(Error::Object)
    ));
    let mut wrong_workspace = objects.clone();
    wrong_workspace[1].1 = configuration(WORKSPACE + 1, 2);
    wrong_workspace[1].0 = raw_store_object_id(&wrong_workspace[1].1);
    let mut selection = SelectionRecord::parse(&wrong_workspace[0].1).unwrap();
    selection.next_configuration_object_id = wrong_workspace[1].0;
    selection.encode_into(&mut wrong_workspace[0].1).unwrap();
    wrong_workspace[0].0 = raw_store_object_id(&wrong_workspace[0].1);
    let wrong_locator = InitialBlueprintSelectionObjectId::new(wrong_workspace[0].0).unwrap();
    assert!(matches!(
        recover(wrong_locator, &wrong_workspace, &mut scratch),
        Err(Error::Input)
    ));
}

#[test]
fn short_scratch_and_wrong_signed_locator_start_no_later_read() {
    let (locator, objects) = fixture(false);
    let mut short = vec![0; blueprint_selection::CONFIGURATION_HEADER_BYTES + 63];
    assert!(matches!(
        recover(locator, &objects, &mut short),
        Err(Error::Input)
    ));
    let wrong = InitialBlueprintSelectionObjectId::new([0x99; 32]).unwrap();
    let mut scratch = vec![0; 1024];
    assert!(matches!(
        recover(wrong, &objects, &mut scratch),
        Err(Error::Read(()))
    ));
}

#[test]
fn rejected_last_usable_closure_stops_before_reading_next() {
    let (locator, objects) = fixture(true);
    let mut scratch = vec![0; 1024];
    let mut reads = Vec::new();
    let result = read_initial(
        STORE,
        WORKSPACE,
        locator,
        &mut scratch,
        |id, output| {
            reads.push(id);
            let bytes = &objects.iter().find(|(key, _)| *key == id).ok_or(())?.1;
            output[..bytes.len()].copy_from_slice(bytes);
            Ok::<_, ()>((bytes.len() as u64, bytes.len()))
        },
        |configuration| configuration.configuration_revision() != 1,
    );
    assert!(matches!(result, Err(Error::Input)));
    assert_eq!(reads, [objects[0].0, objects[2].0]);
}
