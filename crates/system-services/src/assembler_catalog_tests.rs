//! Typed DescribeCatalog scripts with test-only handles. No assembler Entry or selector claim.
extern crate std;

use super::*;

#[test]
fn named_grant_source_joins_the_machine_owner_and_complete_checked_object() {
    use package_native_core::initial_capability_bindings::{GrantObject, GrantRef};
    let base = packaging::boot_native_source::qemu_system_source_fixture()
        .unwrap()
        .selection();
    let row = packaging::qemu_virt_m1_c3::m1_ordinary_named_grant_sources()[1];
    let selection = base.with_named_grants(&[row]).unwrap();
    let owner = selection.owner_policy();
    let named = GrantRef {
        workspace: owner.workspace,
        deployment: owner.assembler_deployment,
        grant: row.grant,
    };
    let object = GrantObject {
        object: row.object,
        kind: row.kind,
        interface: Some(shared::package_service_requirements::ServiceRequirement {
            interface_id: row.interface_id,
            interface_revision: row.interface_revision,
            contract_digest: row.contract_digest,
        }),
    };
    assert_eq!(
        checked_named_grant_source(selection, named, object),
        Some(row)
    );
    assert_eq!(
        checked_named_grant_source(
            selection,
            GrantRef {
                deployment: "other",
                ..named
            },
            object
        ),
        None
    );
    let mut drifted = object;
    drifted.interface.as_mut().unwrap().contract_digest[0] ^= 1;
    assert_eq!(checked_named_grant_source(selection, named, drifted), None);
    assert_eq!(
        checked_named_grant_source(
            selection,
            GrantRef {
                workspace: owner.workspace + 1,
                ..named
            },
            object
        ),
        None
    );
}
use crate::package_catalog;
use shared::bootstrap_catalog::{Catalog, CatalogBinding};
use shared::kernel_abi::*;
use shared::package_catalog_service as receipt;
use std::{collections::VecDeque, vec, vec::Vec};

const PROCESS: RawHandle = RawHandle::new(71, 1, HandleType::Process).unwrap();
const CLOCK: RawHandle = RawHandle::new(72, 1, HandleType::Clock).unwrap();
const ENDPOINT: RawHandle = RawHandle::new(73, 1, HandleType::Endpoint).unwrap();
const BUFFER: RawHandle = RawHandle::new(74, 1, HandleType::Buffer).unwrap();
const SNAPSHOT: RawHandle = RawHandle::new(75, 1, HandleType::Buffer).unwrap();
const INVOCATION: RawHandle = RawHandle::new(76, 1, HandleType::Invocation).unwrap();

fn envelope(status: receipt::Status, bytes: u64) -> InvocationResultEnvelope {
    InvocationResultEnvelope {
        transport_status: KernelStatus::Success,
        provider_status: status as u32,
        delivery_status: KernelStatus::Success,
        result_attachment_count: 0,
        delivered_attachment_count: 0,
        inline_words: [bytes, 0],
        attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
    }
}

fn request() -> receipt::Request {
    receipt::Request::DescribeCatalog {
        buffer_offset: 0,
        buffer: BUFFER,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Clock,
    Snapshot,
    Start,
    SnapshotClose,
    Sleep,
    Wait,
    Cancel,
    Take,
    Close,
}
use Event::*;

struct Response {
    request: receipt::Request,
    envelope: InvocationResultEnvelope,
    body: Vec<u8>,
}

struct Fake {
    owner: *mut u8,
    expected: receipt::Request,
    responses: VecDeque<Response>,
    active: Option<Response>,
    faults: VecDeque<(Event, KernelCallError)>,
    events: Vec<Event>,
    waits: Vec<AbsoluteDeadline>,
    snapshot_end: Option<AbsoluteDeadline>,
    ticks: u64,
}

impl Fake {
    fn new(owner: *mut u8, responses: Vec<Response>) -> Self {
        Self::with_request(owner, request(), responses)
    }
    fn with_request(owner: *mut u8, expected: receipt::Request, responses: Vec<Response>) -> Self {
        Self {
            owner,
            expected,
            responses: responses.into(),
            active: None,
            faults: VecDeque::new(),
            events: Vec::new(),
            waits: Vec::new(),
            snapshot_end: None,
            ticks: 0,
        }
    }
    fn fail(&mut self, event: Event, status: KernelStatus) {
        self.faults
            .push_back((event, KernelCallError::Kernel(status)));
    }
    unsafe fn run(&mut self, call: TrapCall) -> Result<KernelCallSuccess, KernelCallError> {
        let decoded = decode_request(call.call() as u64, call.words()).unwrap();
        let event = match decoded {
            DecodedKernelRequest::WaitControl(wait) => {
                if matches!(
                    wait.arguments,
                    WaitArguments::Many {
                        spec_count: 0,
                        spec_buffer: RawHandle::INVALID,
                    }
                ) {
                    assert_eq!(
                        wait.deadline.clock_epoch,
                        self.snapshot_end.unwrap().clock_epoch
                    );
                    assert!(wait.deadline.ticks <= self.snapshot_end.unwrap().ticks);
                    self.events.push(Sleep);
                    self.ticks = wait.deadline.ticks;
                    return Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded));
                }
                assert_eq!(
                    wait.arguments,
                    WaitArguments::One {
                        target: INVOCATION,
                        interests: INVOCATION_TERMINAL,
                        expected: 0,
                    }
                );
                self.waits.push(wait.deadline);
                Wait
            }
            DecodedKernelRequest::CapInvoke(cap) => match (cap.target, cap.control.operation()) {
                (CLOCK, CLOCK_OPERATION_NOW) => Clock,
                (PROCESS, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER) => {
                    assert_eq!(cap.inline_words[0], self.owner as u64);
                    self.expected = self.responses.front().unwrap().request;
                    let mut encoded = [0; receipt::MAX_DESCRIPTOR_BYTES];
                    let n = self
                        .expected
                        .encode_descriptor(cap.deadline, &mut encoded)
                        .unwrap();
                    let bytes = core::slice::from_raw_parts(
                        cap.inline_words[0] as *const u8,
                        cap.inline_words[1] as usize,
                    );
                    assert_eq!(bytes, &encoded[..n]);
                    self.snapshot_end = Some(cap.deadline);
                    Snapshot
                }
                (ENDPOINT, _) => {
                    assert_eq!(
                        call,
                        TrapCall::endpoint_invoke_start(
                            ENDPOINT,
                            self.expected.operation(),
                            0,
                            [0; 2],
                            SNAPSHOT,
                            u8::from(self.expected.buffer() != RawHandle::INVALID),
                            self.snapshot_end.unwrap(),
                        )
                        .unwrap()
                    );
                    assert!(
                        core::slice::from_raw_parts(self.owner, WINDOW_BYTES)
                            .iter()
                            .all(|byte| *byte == 0),
                        "descriptor bytes must be erased before transfer"
                    );
                    Start
                }
                (SNAPSHOT, META_OPERATION_CLOSE) => SnapshotClose,
                (INVOCATION, INVOCATION_OPERATION_CANCEL) => Cancel,
                (INVOCATION, INVOCATION_OPERATION_TAKE_RESULT) => Take,
                (INVOCATION, META_OPERATION_CLOSE) => Close,
                _ => panic!("unexpected cap call {cap:?}"),
            },
            other => panic!("unexpected request {other:?}"),
        };
        self.events.push(event);
        if self.faults.front().is_some_and(|(next, _)| *next == event) {
            return Err(self.faults.pop_front().unwrap().1);
        }
        let words = match event {
            Clock => {
                self.ticks += 100;
                [self.ticks, 1, 1]
            }
            Snapshot => {
                let DecodedKernelRequest::CapInvoke(cap) = decoded else {
                    unreachable!()
                };
                [SNAPSHOT.raw(), cap.inline_words[1], 0]
            }
            Start => {
                self.active = self.responses.pop_front();
                [INVOCATION.raw(), 0, 0]
            }
            Wait => [0, 1, pack_wait_observation(0, INVOCATION_TERMINAL)],
            Take => {
                let DecodedKernelRequest::CapInvoke(cap) = decoded else {
                    unreachable!()
                };
                let response = self.active.as_ref().unwrap();
                let output = core::slice::from_raw_parts_mut(
                    cap.inline_words[0] as *mut u8,
                    cap.inline_words[1] as usize,
                );
                let n = response.envelope.encode(output).unwrap();
                if !response.body.is_empty() && !self.owner.is_null() {
                    core::ptr::copy_nonoverlapping(
                        response.body.as_ptr(),
                        self.owner,
                        response.body.len(),
                    );
                }
                [n as u64, 0, 0]
            }
            SnapshotClose | Cancel | Close => {
                if event == Close {
                    self.active = None;
                }
                [0, 0, 0]
            }
            Sleep => unreachable!(),
        };
        Ok(KernelCallSuccess { words })
    }
}

#[repr(align(4096))]
struct Page([u8; WINDOW_BYTES]);

#[test]
fn source_acquisition_uses_no_buffer_and_requires_exact_checked_reply_without_retry() {
    // Synthetic wire data: no actual Package, Source reference, MM, keeper or Guest claim.
    let expected = shared::sealed_object::ContentBinding {
        store_id: [1; 32],
        publication: receipt::NodePublication {
            revision: [2; 32],
            winner_record_id: [3; 32],
            ref_sequence: 19,
        },
        trust_epoch: 7,
        object_index: 4,
        kind: shared::package_manifest::ObjectKind::NativeElf,
        object_hash: [5; 32],
        byte_length: 4097,
        maximum_permissions: shared::sealed_object::PERMISSION_READ_EXECUTE,
    };
    let request = receipt::Request::AcquireSource {
        revision: expected.publication.revision,
        object_index: expected.object_index,
    };
    let source = RawHandle::new(81, 1, HandleType::Source).unwrap();
    let success = InvocationResultEnvelope {
        transport_status: KernelStatus::Success,
        provider_status: receipt::Status::Success as u32,
        delivery_status: KernelStatus::Success,
        result_attachment_count: 1,
        delivered_attachment_count: 1,
        inline_words: [4097, 5],
        attachments: {
            let mut handles = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
            handles[0] = source;
            handles
        },
    };
    for variant in 0..6 {
        let mut page = Page([0xa5; WINDOW_BYTES]);
        let owner = page.0.as_mut_ptr();
        let mut reply = success;
        match variant {
            1 => reply.inline_words[0] += 1,
            2 => reply.inline_words[1] = 1,
            3 => reply.attachments[0] = BUFFER,
            4 => {
                reply.result_attachment_count = 0;
                reply.delivered_attachment_count = 0;
                reply.attachments[0] = RawHandle::INVALID;
            }
            _ => {}
        }
        let mut fake = Fake::with_request(
            owner,
            request,
            vec![Response {
                request,
                envelope: reply,
                body: vec![],
            }],
        );
        if variant == 5 {
            fake.fail(Close, KernelStatus::AuditUnavailable);
        }
        let result = unsafe {
            acquire_source_with(
                expected,
                PROCESS,
                CLOCK,
                ENDPOINT,
                owner,
                1000,
                AbsoluteDeadline::new(1000, 1),
                &mut |call| fake.run(call),
            )
        };
        match variant {
            0 => assert_eq!(result, Ok(source)),
            1 | 2 => assert_eq!(result, Err(Error::Body)),
            3 | 4 => assert_eq!(result, Err(Error::Protocol(receipt::Error::Shape))),
            5 => assert_eq!(
                result,
                Err(Error::Kernel(KernelCallError::NonCanonicalSuccess))
            ),
            _ => unreachable!(),
        }
        assert_eq!(
            fake.events.iter().filter(|&&event| event == Start).count(),
            1
        );
        assert_eq!(
            fake.events.iter().filter(|&&event| event == Close).count(),
            1
        );
        assert!(page.0.iter().all(|byte| *byte == 0));
    }
}

#[test]
fn selected_load_plan_retains_full_code_bindings_from_the_same_checked_inputs() {
    // Original artifact reader/checker handles the signed inputs opaquely. Publication rows
    // remain finite synthetic facts; this proves metadata retention, not native Source delivery.
    let candidate = native_graph_candidate_with_sequence(None, false, 19)
        .unwrap()
        .unwrap();
    let record = shared::native_assembly::NativeAssemblyRecord::parse(candidate.record()).unwrap();
    let launch = candidate.launch().unwrap();
    assert!(launch.projection.starts_with(b"SOSNLDP2"));
    assert!(launch.sources.len() >= 2);
    for content in &launch.sources {
        assert_eq!(content.validate(), Ok(()));
        assert_eq!(content.store_id, record.store_id());
        assert_eq!(content.trust_epoch, 1);
        assert_eq!(
            content.kind,
            shared::package_manifest::ObjectKind::NativeElf
        );
        assert_eq!(
            content.maximum_permissions,
            shared::sealed_object::PERMISSION_READ_EXECUTE
        );
        assert_eq!(
            Some(content.publication),
            (0..record.publication_count())
                .filter_map(|i| record.publication(i))
                .find(|p| p.revision == content.publication.revision)
        );
    }
    assert_eq!(launch.sources[0].publication.ref_sequence, 19);
}

#[test]
fn publication_sources_reuse_code_then_cover_missing_rows_in_record_order() {
    use package_native_core::dependency_bindings::PackageInput;
    use shared::{package_manifest::PackageManifest, package_record::PackageRecord, sealed_object};
    let candidate = native_graph_candidate(None, false).unwrap().unwrap();
    let record = shared::native_assembly::NativeAssemblyRecord::parse(candidate.record()).unwrap();
    let objects: Vec<Vec<&[u8]>> = candidate
        .packages()
        .iter()
        .map(|p| p.objects().iter().map(|o| o.as_slice()).collect())
        .collect();
    let packages: Vec<_> = candidate
        .packages()
        .iter()
        .zip(&objects)
        .map(|(p, objects)| PackageInput {
            manifest: PackageRecord::parse(p.record()).unwrap().manifest_bytes(),
            objects,
            provenance: p.provenance(),
        })
        .collect();
    let code = &candidate.launch().unwrap().sources;
    let mut complete = code.clone();
    complete_publication_sources(record, &packages, 1, &mut complete).unwrap();
    assert_eq!(&complete, code); // No new reference for a publication already covered by code.

    // Exercise the private coverage seam with one/all code rows omitted. This does not
    // claim the omitted roster itself is a checked LoadPlan or authorize an acquisition.
    for mut sources in [vec![code[0]], vec![]] {
        let original = sources.clone();
        complete_publication_sources(record, &packages, 1, &mut sources).unwrap();
        assert_eq!(&sources[..original.len()], &original);
        let missing: Vec<_> = (0..record.publication_count())
            .map(|i| record.publication(i).unwrap())
            .filter(|p| !original.iter().any(|s| s.publication == *p))
            .collect();
        assert_eq!(sources.len(), original.len() + missing.len());
        for (source, publication) in sources[original.len()..].iter().zip(missing) {
            let manifest = packages
                .iter()
                .map(|p| PackageManifest::parse(p.manifest).unwrap())
                .find(|m| m.revision_digest() == publication.revision)
                .unwrap();
            let object = manifest.object(0).unwrap();
            assert_eq!(source.publication, publication);
            assert_eq!(source.store_id, record.store_id());
            assert_eq!(source.trust_epoch, 1);
            assert_eq!(source.object_index, 0);
            assert_eq!(source.kind, object.kind);
            assert_eq!(source.object_hash, object.hash);
            assert_eq!(source.byte_length, object.byte_length);
            assert_eq!(source.maximum_permissions, sealed_object::PERMISSION_READ);
        }
    }
    for field in 0..4 {
        let mut sources = vec![code[0]];
        match field {
            0 => sources[0].store_id[0] ^= 1,
            1 => sources[0].trust_epoch += 1,
            2 => sources[0].publication.ref_sequence += 1,
            3 => sources[0].maximum_permissions = sealed_object::PERMISSION_READ,
            _ => unreachable!(),
        }
        let before = sources.clone();
        assert_eq!(
            complete_publication_sources(record, &packages, 1, &mut sources),
            Err(Error::Body)
        );
        assert_eq!(sources, before);
    }
    let mut sources = vec![];
    assert_eq!(
        complete_publication_sources(record, &[], 1, &mut sources),
        Err(Error::Body)
    );
    assert!(sources.is_empty());
}

#[test]
fn publication_source_uses_first_eligible_object_and_rejects_no_eligible_object() {
    use package_native_core::dependency_bindings::PackageInput;
    use shared::{
        native_assembly,
        package_manifest::{self, ManifestInput, Object, ObjectKind, PackageManifest},
        package_requirements::{PackageContentRequirements, PackageVersion},
        package_service_requirements::PackageServiceRequirements,
    };
    let mut cb = [0; 24];
    shared::package_requirements::encode(&[], &mut cb).unwrap();
    let content = PackageContentRequirements::parse(&cb).unwrap();
    let mut sb = [0; 24];
    shared::package_service_requirements::encode(&[], &mut sb).unwrap();
    let services = PackageServiceRequirements::parse(&sb).unwrap();
    let max = shared::memory_service::MM_SOURCE_MAX_BYTES;
    // Canonical codec facts only; these resource-only manifests carry no signed trust or
    // actual Package winner. The complete checker remains upstream of the private seam.
    for (lengths, expected) in [
        ([0, max + 1, 4], Some(2)),
        ([0, max, 4], Some(1)),
        ([0, max + 1, 0], None),
    ] {
        let objects: Vec<_> = ["a", "b", "c"]
            .into_iter()
            .zip(lengths)
            .map(|(path, byte_length)| Object {
                path,
                kind: ObjectKind::Content,
                byte_length,
                hash: [7; 32],
            })
            .collect();
        let input = ManifestInput {
            package_id: [1; 32],
            version: PackageVersion {
                major: 1,
                minor: 0,
                patch: 0,
            },
            objects: &objects,
            executables: &[],
            entries: &[],
            exports: &[],
            interfaces: &[],
            states: &[],
            aliases: &[],
            content: &content,
            services: &services,
        };
        let mut manifest_bytes = vec![0; 4096];
        let n = package_manifest::encode(&input, &mut manifest_bytes).unwrap();
        manifest_bytes.truncate(n);
        let manifest = PackageManifest::parse(&manifest_bytes).unwrap();
        let publication = receipt::NodePublication {
            revision: manifest.revision_digest(),
            winner_record_id: [2; 32],
            ref_sequence: 3,
        };
        let mut record_bytes = vec![0; native_assembly::MAX_BYTES];
        let n = native_assembly::encode(
            native_assembly::RecordInput {
                store_id: INPUT_STORE,
                workspace: 1,
                source_object_id: [4; 32],
                source_bytes: 8,
                publications: &[publication],
            },
            &mut record_bytes,
        )
        .unwrap();
        let record = native_assembly::NativeAssemblyRecord::parse(&record_bytes[..n]).unwrap();
        let packages = [PackageInput {
            manifest: &manifest_bytes,
            objects: &[],
            provenance: &[],
        }];
        let mut sources = vec![];
        let result = complete_publication_sources(record, &packages, 1, &mut sources);
        match expected {
            Some(index) => {
                assert_eq!(result, Ok(()));
                assert_eq!(sources.len(), 1);
                assert_eq!(sources[0].object_index, index);
                assert_eq!(sources[0].byte_length, lengths[index as usize]);
                assert_eq!(
                    sources[0].maximum_permissions,
                    shared::sealed_object::PERMISSION_READ
                );
            }
            None => {
                assert_eq!(result, Err(Error::Body));
                assert!(sources.is_empty());
            }
        }
    }
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn native_first_publication_matches_package_binding_and_rejects_permission_drift() {
    use ed25519_dalek::{Signer, SigningKey};
    use package_native_core::dependency_bindings::PackageInput;
    use shared::{
        build_provenance::*,
        native_assembly,
        package_manifest::{ObjectKind, PackageManifest},
        sealed_object,
    };
    let mut bytes =
        include_bytes!("../../packaging/tests/fixtures/native-content/provider1.manifest").to_vec();
    let contract =
        include_bytes!("../../packaging/tests/fixtures/native-content/answer.contract").as_slice();
    let elf =
        include_bytes!("../../packaging/tests/fixtures/native-content/provider1.elf").as_slice();
    // Reorder this real Native package into a legal Native-first manifest; update the
    // actual executable/export references, then check all content/profile/provenance bytes.
    let original = PackageManifest::parse(&bytes).unwrap();
    assert_eq!(original.counts()[0], 2);
    assert_eq!(original.object(0).unwrap().kind, ObjectKind::AbiContract);
    assert_eq!(original.object(1).unwrap().kind, ObjectKind::NativeElf);
    let first = bytes[128..432].to_vec();
    let second = bytes[432..736].to_vec();
    bytes[128..432].copy_from_slice(&second);
    bytes[432..736].copy_from_slice(&first);
    for (at, path) in [(128, "bin/provider"), (432, "contracts/answer")] {
        bytes[at..at + 2].copy_from_slice(&(path.len() as u16).to_le_bytes());
        bytes[at + 48..at + 304].fill(0);
        bytes[at + 48..at + 48 + path.len()].copy_from_slice(path.as_bytes());
    }
    bytes[736..740].copy_from_slice(&0u32.to_le_bytes());
    bytes[952..960].copy_from_slice(&1u64.to_le_bytes());
    let manifest = PackageManifest::parse(&bytes).unwrap();
    let objects = [elf, contract];
    package_native_core::native_profile::check_package(&manifest, &objects).unwrap();
    let signer = SigningKey::from_bytes(&[41; 32]); // Isolated Host fixture key.
    let key = TrustedProvenanceKey::from_public_key(signer.verifying_key().to_bytes()).unwrap();
    let mut payload = BuildProvenanceView::parse(include_bytes!(
        "../../packaging/tests/fixtures/native-provenance/provider1.provenance"
    ))
    .unwrap()
    .payload();
    payload.package_revision_digest = manifest.revision_digest();
    let prefix = encode_build_provenance_signed_prefix(payload, key.key_id()).unwrap();
    let provenance =
        encode_build_provenance_attestation(prefix, signer.sign(&prefix).to_bytes()).unwrap();
    package_native_core::native_elf::verify_package_provenance_set(
        &manifest,
        &objects,
        &provenance,
        1,
        &[key],
    )
    .unwrap();
    let publication = receipt::NodePublication {
        revision: manifest.revision_digest(),
        winner_record_id: [2; 32],
        ref_sequence: 19,
    };
    let mut record_bytes = vec![0; native_assembly::MAX_BYTES];
    let n = native_assembly::encode(
        native_assembly::RecordInput {
            store_id: INPUT_STORE,
            workspace: 1,
            source_object_id: [4; 32],
            source_bytes: 8,
            publications: &[publication],
        },
        &mut record_bytes,
    )
    .unwrap();
    let record = native_assembly::NativeAssemblyRecord::parse(&record_bytes[..n]).unwrap();
    let packages = [PackageInput {
        manifest: &bytes,
        objects: &objects,
        provenance: &provenance,
    }];
    let mut sources = vec![]; // Coverage only: no checked code members or mapping are added.
    complete_publication_sources(record, &packages, 1, &mut sources).unwrap();
    assert_eq!(sources.len(), 1);
    let expected = sources[0];
    assert_eq!(expected.object_index, 0);
    assert_eq!(expected.kind, ObjectKind::NativeElf);
    // Synthetic publication/allocation and IPC table handle; no actual Source or Raw claim.
    let object = crate::package_raw::tests::source_object_fixture(expected, elf);
    let provider = crate::package_runtime::tests::source_binding_for_test(INPUT_STORE, &object);
    assert_eq!(expected, provider);
    assert_eq!(
        provider.maximum_permissions,
        sealed_object::PERMISSION_READ_EXECUTE
    );
    let source = RawHandle::new(81, 1, HandleType::Source).unwrap();
    let request = receipt::Request::AcquireSource {
        revision: publication.revision,
        object_index: 0,
    };
    for drift in [false, true] {
        let reply = InvocationResultEnvelope {
            transport_status: KernelStatus::Success,
            provider_status: receipt::Status::Success as u32,
            delivery_status: KernelStatus::Success,
            result_attachment_count: 1,
            delivered_attachment_count: 1,
            inline_words: [
                provider.byte_length,
                if drift {
                    sealed_object::PERMISSION_READ
                } else {
                    provider.maximum_permissions
                },
            ],
            attachments: {
                let mut a = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
                a[0] = source;
                a
            },
        };
        let mut page = Page([0; WINDOW_BYTES]);
        let mut fake = Fake::with_request(
            page.0.as_mut_ptr(),
            request,
            vec![Response {
                request,
                envelope: reply,
                body: vec![],
            }],
        );
        let result = unsafe {
            acquire_source_with(
                expected,
                PROCESS,
                CLOCK,
                ENDPOINT,
                page.0.as_mut_ptr(),
                1000,
                AbsoluteDeadline::new(1000, 1),
                &mut |call| fake.run(call),
            )
        };
        assert_eq!(result, if drift { Err(Error::Body) } else { Ok(source) });
        assert!(fake.responses.is_empty());
        assert!(fake.active.is_none());
        assert!(page.0.iter().all(|&byte| byte == 0));
    }
}

fn receipt_bytes() -> (CatalogBinding, Vec<u8>) {
    let bytes = package_catalog::tests::catalog_bytes();
    let expected = CatalogBinding::for_catalog(
        package_catalog::tests::STORE,
        &Catalog::parse(&bytes).unwrap(),
    )
    .unwrap();
    let verified = package_catalog::verify_published_catalog(
        expected,
        package_catalog::tests::STORE,
        &bytes,
        package_catalog::tests::observed_published_ref,
    )
    .unwrap();
    let mut output = vec![0; receipt::MAX_OBSERVATION_BYTES];
    let written =
        package_catalog::encode_catalog_observation(expected, &verified, &mut output).unwrap();
    output.truncate(written);
    (expected, output)
}

fn describe(
    expected: CatalogBinding,
    owner: *mut u8,
    fake: &mut Fake,
) -> Result<Observation, Error> {
    unsafe {
        describe_catalog_with(
            expected,
            PROCESS,
            CLOCK,
            ENDPOINT,
            BUFFER,
            owner,
            12345,
            &mut |call| fake.run(call),
        )
    }
}

#[test]
fn unaligned_owner_or_zero_ticks_stops_before_any_call() {
    let (expected, body) = receipt_bytes();
    let mut page = Page([0; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![Response {
            request: request(),
            envelope: envelope(receipt::Status::Success, body.len() as u64),
            body,
        }],
    );
    assert_eq!(
        describe(expected, core::ptr::null_mut(), &mut fake),
        Err(Error::Body)
    );
    assert!(fake.events.is_empty());
    let mut fake = Fake::new(1 as *mut u8, vec![]);
    assert_eq!(
        describe(expected, 1 as *mut u8, &mut fake),
        Err(Error::Body)
    );
    assert!(fake.events.is_empty());
    let mut events = Vec::new();
    let result = unsafe {
        describe_catalog_with(
            expected,
            PROCESS,
            CLOCK,
            ENDPOINT,
            BUFFER,
            owner,
            0,
            &mut |_call| {
                events.push("trap");
                Ok(KernelCallSuccess { words: [0, 0, 0] })
            },
        )
    };
    assert_eq!(result, Err(Error::Body));
    assert!(events.is_empty());
}

#[test]
fn authorized_success_is_rebound_to_the_independent_expected_binding() {
    let (expected, body) = receipt_bytes();
    let mut page = Page([0xa5; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![Response {
            request: request(),
            envelope: envelope(receipt::Status::Success, body.len() as u64),
            body: body.clone(),
        }],
    );
    let observation = describe(expected, owner, &mut fake).unwrap();
    assert_eq!(observation.store_id, expected.store_id());
    assert_eq!(observation.object_id, expected.object_id());
    assert_eq!(observation.commitment, expected.commitment());
    assert_eq!(observation.byte_length, expected.byte_length());
    assert_eq!(observation.node_count, 1);
    assert_eq!(fake.events.len(), 7);
    let other = CatalogBinding::for_catalog(
        [0x66; 32],
        &Catalog::parse(&package_catalog::tests::catalog_bytes()).unwrap(),
    )
    .unwrap();
    let mut page = Page([0xa5; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![Response {
            request: request(),
            envelope: envelope(receipt::Status::Success, body.len() as u64),
            body,
        }],
    );
    assert_eq!(
        describe(other, owner, &mut fake),
        Err(Error::Protocol(receipt::Error::Binding))
    );
}

#[test]
fn catalog_readiness_retries_only_a_known_unstarted_call_under_original_end() {
    let (expected, body) = receipt_bytes();
    let catalog = package_catalog::tests::catalog_bytes();
    let ticks = shared::system_boot::ASSEMBLER_CALL_DEADLINE_TICKS;
    let end = AbsoluteDeadline::new(100 + ticks, 1);
    for (range, status) in [
        (false, KernelStatus::WouldBlock),
        (true, KernelStatus::WouldBlock),
        (false, KernelStatus::ResourceExhausted),
        (true, KernelStatus::ResourceExhausted),
    ] {
        let mut page = Page([0xa5; WINDOW_BYTES]);
        let owner = page.0.as_mut_ptr();
        let response = if range {
            range_response(
                range_request(0, catalog.len() as u64),
                catalog.len() as u64,
                catalog.clone(),
            )
        } else {
            Response {
                request: request(),
                envelope: envelope(receipt::Status::Success, body.len() as u64),
                body: body.clone(),
            }
        };
        let mut fake = Fake::new(owner, vec![response]);
        fake.fail(Start, status);
        if range {
            let mut destination = vec![0; catalog.len()];
            assert_eq!(
                unsafe {
                    read_catalog_range_with(
                        expected,
                        PROCESS,
                        CLOCK,
                        ENDPOINT,
                        BUFFER,
                        owner,
                        ticks,
                        &mut destination,
                        &mut |call| fake.run(call),
                    )
                },
                Ok(catalog.len())
            );
            assert_eq!(destination, catalog);
        } else {
            assert!(unsafe {
                describe_catalog_with(
                    expected,
                    PROCESS,
                    CLOCK,
                    ENDPOINT,
                    BUFFER,
                    owner,
                    ticks,
                    &mut |call| fake.run(call),
                )
            }
            .is_ok());
        }
        assert_eq!(
            fake.events,
            [
                Clock,
                Snapshot,
                Start,
                SnapshotClose,
                Clock,
                Sleep,
                Snapshot,
                Start,
                SnapshotClose,
                Wait,
                Take,
                Close
            ]
        );
        assert_eq!(fake.snapshot_end, Some(end));
        assert_eq!(fake.waits, [end]);
        assert!(fake.ticks > shared::system_boot::ASSEMBLER_IDLE_SLEEP_TICKS);
        assert!(fake.ticks < end.ticks);
        assert!(fake.responses.is_empty());
        assert!(fake.active.is_none());
    }

    // Accepted calls and an uncertain descriptor Close keep their original failure path.
    // Neither can be converted into another Start by the readiness retry.
    for (accepted, status) in [
        (false, KernelStatus::WouldBlock),
        (true, KernelStatus::WouldBlock),
        (false, KernelStatus::ResourceExhausted),
        (true, KernelStatus::ResourceExhausted),
    ] {
        let mut page = Page([0; WINDOW_BYTES]);
        let owner = page.0.as_mut_ptr();
        let mut fake = Fake::new(
            owner,
            vec![Response {
                request: request(),
                envelope: envelope(receipt::Status::Success, body.len() as u64),
                body: body.clone(),
            }],
        );
        if accepted {
            fake.fail(Wait, status);
        } else {
            fake.fail(Start, status);
            fake.fail(SnapshotClose, KernelStatus::AuditUnavailable);
        }
        assert_eq!(
            describe(expected, owner, &mut fake),
            Err(Error::Kernel(KernelCallError::NonCanonicalSuccess))
        );
        assert_eq!(
            fake.events.iter().filter(|&&event| event == Start).count(),
            1
        );
        assert!(!fake.events.contains(&Sleep));
    }
}

#[test]
fn unavailable_is_not_success_even_when_the_window_holds_a_receipt() {
    let (expected, body) = receipt_bytes();
    let mut page = Page([0xa5; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![Response {
            request: request(),
            envelope: envelope(receipt::Status::Unavailable, 0),
            body,
        }],
    );
    assert_eq!(
        describe(expected, owner, &mut fake),
        Err(Error::Provider(receipt::Status::Unavailable))
    );
    assert_eq!(fake.events.len(), 7);
}

#[test]
fn not_authorized_does_not_parse_the_owner_window() {
    let (expected, body) = receipt_bytes();
    let mut page = Page([0xa5; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![Response {
            request: request(),
            envelope: envelope(receipt::Status::NotAuthorized, 0),
            body,
        }],
    );
    assert_eq!(
        describe(expected, owner, &mut fake),
        Err(Error::Provider(receipt::Status::NotAuthorized))
    );
}

#[test]
fn timeout_reaps_the_same_invocation_and_does_not_parse_the_owner() {
    let (expected, body) = receipt_bytes();
    let mut page = Page([0xa5; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![Response {
            request: request(),
            envelope: envelope(receipt::Status::Success, body.len() as u64),
            body,
        }],
    );
    fake.fail(Wait, KernelStatus::DeadlineExceeded);
    assert_eq!(
        describe(expected, owner, &mut fake),
        Err(Error::Kernel(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
        )))
    );
    assert_eq!(
        &fake.events[..],
        &[
            Clock,
            Snapshot,
            Start,
            SnapshotClose,
            Wait,
            Cancel,
            Clock,
            Wait,
            Take,
            Close
        ]
    );
}

fn range_request(offset: u64, requested: u64) -> receipt::Request {
    receipt::Request::ReadCatalogRange {
        catalog_offset: offset,
        requested_bytes: requested,
        buffer_offset: 0,
        buffer: BUFFER,
    }
}

fn range_response(request: receipt::Request, total: u64, body: Vec<u8>) -> Response {
    let mut envelope = envelope(receipt::Status::Success, total);
    envelope.inline_words = [total, body.len() as u64];
    Response {
        request,
        envelope,
        body,
    }
}

fn read_range(
    expected: CatalogBinding,
    destination: &mut [u8],
    owner: *mut u8,
    fake: &mut Fake,
) -> Result<usize, Error> {
    unsafe {
        read_catalog_range_with(
            expected,
            PROCESS,
            CLOCK,
            ENDPOINT,
            BUFFER,
            owner,
            12345,
            destination,
            &mut |call| fake.run(call),
        )
    }
}

#[test]
fn catalog_range_copies_the_bound_object_through_the_owner_window() {
    let bytes = package_catalog::tests::catalog_bytes();
    let expected = CatalogBinding::for_catalog(
        package_catalog::tests::STORE,
        &Catalog::parse(&bytes).unwrap(),
    )
    .unwrap();
    let mut page = Page([0xa5; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut dest = vec![0xa5; bytes.len() + 8];
    let mut fake = Fake::new(
        owner,
        vec![range_response(
            range_request(0, bytes.len() as u64),
            bytes.len() as u64,
            bytes.clone(),
        )],
    );
    assert_eq!(
        read_range(expected, &mut dest, owner, &mut fake).unwrap(),
        bytes.len()
    );
    assert_eq!(&dest[..bytes.len()], bytes);
    assert!(dest[bytes.len()..].iter().all(|&b| b == 0xa5));
}

#[test]
fn catalog_range_unavailable_is_not_an_empty_catalog() {
    let bytes = package_catalog::tests::catalog_bytes();
    let expected = CatalogBinding::for_catalog(
        package_catalog::tests::STORE,
        &Catalog::parse(&bytes).unwrap(),
    )
    .unwrap();
    let mut page = Page([0xa5; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut dest = vec![0xa5; bytes.len()];
    let mut fake = Fake::new(
        owner,
        vec![Response {
            request: range_request(0, bytes.len() as u64),
            envelope: envelope(receipt::Status::Unavailable, 0),
            body: vec![],
        }],
    );
    assert_eq!(
        read_range(expected, &mut dest, owner, &mut fake),
        Err(Error::Provider(receipt::Status::Unavailable))
    );
    assert!(dest.iter().all(|&b| b == 0xa5));
}

#[test]
fn short_destination_or_unaligned_owner_stops_before_any_trap() {
    let bytes = package_catalog::tests::catalog_bytes();
    let expected = CatalogBinding::for_catalog(
        package_catalog::tests::STORE,
        &Catalog::parse(&bytes).unwrap(),
    )
    .unwrap();
    let mut dest = vec![0xa5; bytes.len() - 1];
    let mut events = Vec::new();
    assert_eq!(
        unsafe {
            read_catalog_range_with(
                expected,
                PROCESS,
                CLOCK,
                ENDPOINT,
                BUFFER,
                4096 as *mut u8,
                12345,
                &mut dest,
                &mut |_| {
                    events.push("trap");
                    Ok(KernelCallSuccess { words: [0; 3] })
                },
            )
        },
        Err(Error::Body)
    );
    assert!(events.is_empty());
    assert!(dest.iter().all(|&b| b == 0xa5));
}

const INPUT_STORE: [u8; 32] = [0x91; 32];
const INPUT_POLICY: [u8; 80] = [0x6a; 80];
const INPUT_FRAGMENT_BYTES: usize = 173;
const INPUT_MANIFEST: &[u8] =
    include_bytes!("../../packaging/tests/fixtures/native-content/consumer.manifest");
const INPUT_CONTENT: [&[u8]; 3] = [
    include_bytes!("../../packaging/tests/fixtures/native-content/answer.contract"),
    include_bytes!("../../packaging/tests/fixtures/native-content/consumer.elf"),
    include_bytes!("../../packaging/tests/fixtures/native-content/consumer.entry-contract"),
];
const INPUT_PROVENANCE: &[u8] =
    include_bytes!("../../packaging/tests/fixtures/native-provenance/consumer.provenance");

struct PackageInputFixture {
    expected: CatalogBinding,
    observation: Vec<u8>,
    catalog: Vec<u8>,
    record: Vec<u8>,
    revision: [u8; 32],
    record_id: [u8; 32],
    content: Vec<Vec<u8>>,
    provenance: Vec<u8>,
}

fn input_fixture() -> PackageInputFixture {
    input_fixture_with_provenance(INPUT_PROVENANCE.to_vec())
}

fn input_fixture_with_provenance(provenance: Vec<u8>) -> PackageInputFixture {
    input_fixture_with_bytes(INPUT_MANIFEST, &INPUT_CONTENT, provenance)
}

fn input_fixture_with_bytes(
    manifest_bytes: &[u8],
    content_bytes: &[&[u8]],
    provenance: Vec<u8>,
) -> PackageInputFixture {
    use shared::{
        bootstrap_catalog::{self, Action, Catalog},
        package_manifest::{self, PackageManifest},
        package_object_storage::RootDescriptor,
        package_record::{self, PackageRecord, RecordInput},
        raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN,
    };

    let manifest = PackageManifest::parse(manifest_bytes).unwrap();
    let content: Vec<Vec<u8>> = content_bytes
        .iter()
        .take(manifest.counts()[0])
        .map(|bytes| bytes.to_vec())
        .collect();
    assert_eq!(content.len(), manifest.counts()[0]);
    let roots: Vec<_> = content
        .iter()
        .enumerate()
        .map(|(index, bytes)| {
            let object = manifest.object(index).unwrap();
            assert_eq!(bytes.len() as u64, object.byte_length);
            assert_eq!(package_manifest::object_hash(bytes), object.hash);
            RootDescriptor::new(object.byte_length, object.hash, [index as u8 + 1; 32]).unwrap()
        })
        .collect();
    let provenance_root = RootDescriptor::new(
        provenance.len() as u64,
        package_manifest::object_hash(&provenance),
        [0x77; 32],
    )
    .unwrap();
    let mut record = vec![0; package_record::MAX_BYTES];
    let record_length = package_record::encode(
        &RecordInput {
            manifest: manifest_bytes,
            objects: &roots,
            policy_component: &INPUT_POLICY,
            attestation_count: (provenance.len() / shared::build_provenance::BUILD_PROVENANCE_BYTES)
                as u32,
            provenance: provenance_root,
        },
        &mut record,
    )
    .unwrap();
    record.truncate(record_length);
    let parsed_record = PackageRecord::parse(&record).unwrap();
    let revision = parsed_record.manifest().revision_digest();

    let mut forest = Vec::new();
    forest.extend_from_slice(&1u16.to_le_bytes());
    forest.extend_from_slice(&0u16.to_le_bytes());
    forest.extend_from_slice(&1u16.to_le_bytes());
    forest.extend_from_slice(&revision);
    forest.extend_from_slice(&[0; 4]);
    let mut catalog = vec![0; 256];
    let catalog_length = bootstrap_catalog::encode(
        &[Action {
            name: "run",
            entry: 0,
            executable: 0,
        }],
        &forest,
        &mut catalog,
    )
    .unwrap();
    catalog.truncate(catalog_length);
    let expected =
        CatalogBinding::for_catalog(INPUT_STORE, &Catalog::parse(&catalog).unwrap()).unwrap();
    let record_id = {
        let mut hash = blake3::Hasher::new();
        hash.update(RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
        hash.update(&record);
        *hash.finalize().as_bytes()
    };
    let mut observation = receipt::Observation {
        store_id: INPUT_STORE,
        object_id: expected.object_id(),
        commitment: expected.commitment(),
        byte_length: expected.byte_length(),
        action_count: 1,
        node_count: 1,
        nodes: [receipt::NodePublication {
            revision: [0; 32],
            winner_record_id: [0; 32],
            ref_sequence: 0,
        }; shared::dependency_forest::MAX_NODES],
    };
    observation.nodes[0] = receipt::NodePublication {
        revision,
        winner_record_id: record_id,
        ref_sequence: 19,
    };
    let mut observation_bytes = vec![0; receipt::MAX_OBSERVATION_BYTES];
    let observation_length = observation.encode(&mut observation_bytes).unwrap();
    observation_bytes.truncate(observation_length);
    PackageInputFixture {
        expected,
        observation: observation_bytes,
        catalog,
        record,
        revision,
        record_id,
        content,
        provenance,
    }
}

fn input_range_response(request: receipt::Request, total: u64, body: Vec<u8>) -> Response {
    let mut result = envelope(receipt::Status::Success, total);
    result.inline_words = [total, body.len() as u64];
    Response {
        request,
        envelope: result,
        body,
    }
}

fn package_input_responses(fixture: &PackageInputFixture) -> Vec<Response> {
    let mut responses = vec![Response {
        request: receipt::Request::DescribeCatalog {
            buffer_offset: 0,
            buffer: BUFFER,
        },
        envelope: envelope(receipt::Status::Success, fixture.observation.len() as u64),
        body: fixture.observation.clone(),
    }];
    responses.push(input_range_response(
        range_request(0, fixture.catalog.len() as u64),
        fixture.catalog.len() as u64,
        fixture.catalog.clone(),
    ));
    responses.push(input_range_response(
        receipt::Request::ReadRecordRange {
            revision: fixture.revision,
            record_offset: 0,
            requested_bytes: WINDOW_BYTES as u64,
            buffer_offset: 0,
            buffer: BUFFER,
        },
        fixture.record.len() as u64,
        fixture.record.clone(),
    ));
    for (index, object) in fixture.content.iter().enumerate() {
        let mut offset = 0;
        while offset < object.len() {
            let requested = core::cmp::min(WINDOW_BYTES, object.len() - offset);
            let copied = core::cmp::min(INPUT_FRAGMENT_BYTES, requested);
            responses.push(input_range_response(
                receipt::Request::ReadContentRange {
                    revision: fixture.revision,
                    object_index: index as u64,
                    content_offset: offset as u64,
                    requested_bytes: requested as u64,
                    buffer_offset: 0,
                    buffer: BUFFER,
                },
                object.len() as u64,
                object[offset..offset + copied].to_vec(),
            ));
            offset += copied;
        }
    }
    let mut offset = 0;
    while offset < fixture.provenance.len() {
        let requested = core::cmp::min(WINDOW_BYTES, fixture.provenance.len() - offset);
        let copied = core::cmp::min(INPUT_FRAGMENT_BYTES, requested);
        responses.push(input_range_response(
            receipt::Request::ReadProvenanceRange {
                revision: fixture.revision,
                provenance_offset: offset as u64,
                requested_bytes: requested as u64,
                buffer_offset: 0,
                buffer: BUFFER,
            },
            fixture.provenance.len() as u64,
            fixture.provenance[offset..offset + copied].to_vec(),
        ));
        offset += copied;
    }
    responses
}

fn input_trusted_key() -> shared::build_provenance::TrustedProvenanceKey {
    shared::build_provenance::TrustedProvenanceKey::from_public_key(*include_bytes!(
        "../../packaging/tests/fixtures/native-provenance/builder.pub"
    ))
    .unwrap()
}

fn input_startup(
    expected: CatalogBinding,
    epoch: u64,
    keys: &[shared::build_provenance::TrustedProvenanceKey],
) -> Vec<u8> {
    let mut trust = vec![0; 16 + keys.len() * 64];
    trust[..8].copy_from_slice(&epoch.to_le_bytes());
    trust[8..12].copy_from_slice(&(keys.len() as u32).to_le_bytes());
    for (key, row) in keys.iter().zip(trust[16..].chunks_exact_mut(64)) {
        row[..32].copy_from_slice(&key.key_id());
        row[32..].copy_from_slice(&key.public_key());
    }
    packaging::boot_root::encode_assembler_boot_provisioning_with_source(
        shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID,
        expected,
        None,
        None,
        &[],
        &trust,
    )
    .unwrap()
}

fn input_selector(bytes: &[u8]) -> PackageBootProvisioning<'_> {
    shared::startup_abi::StartupDataView::parse(bytes)
        .unwrap()
        .assembler_boot_provisioning()
        .unwrap()
        .package_inputs()
}

fn check_inputs(
    expected: CatalogBinding,
    destination: &mut [u8],
    owner: *mut u8,
    fake: &mut Fake,
) -> Result<(), Error> {
    let startup = input_startup(expected, 1, &[input_trusted_key()]);
    unsafe {
        check_package_inputs_with(
            input_selector(&startup),
            PROCESS,
            CLOCK,
            ENDPOINT,
            BUFFER,
            owner,
            1_000_000,
            destination,
            &mut |call| fake.run(call),
        )
    }
}

#[test]
fn package_inputs_bind_publication_and_check_every_fragmented_content_and_proof_byte() {
    let fixture = input_fixture();
    let mut page = Page([0xa5; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut destination = vec![0x5a; shared::package_record::MAX_BYTES];
    let mut fake = Fake::new(owner, package_input_responses(&fixture));

    check_inputs(fixture.expected, &mut destination, owner, &mut fake).unwrap();

    assert!(fake.responses.is_empty());
    assert!(fake.active.is_none());
    assert!(fake.events.iter().filter(|event| **event == Start).count() > 10);
    let final_fragment = fixture.provenance.len() % INPUT_FRAGMENT_BYTES;
    assert_eq!(
        &page.0[..final_fragment],
        &fixture.provenance[fixture.provenance.len() - final_fragment..]
    );
    assert!(page.0[final_fragment..].iter().all(|byte| *byte == 0));
}

fn native_graph_candidate(
    final_clock: Option<[u64; 3]>,
    fail_clear: bool,
) -> Result<Option<CollectedAssembly>, Error> {
    native_graph_candidate_with_sequence(final_clock, fail_clear, 19)
}

#[test]
fn user_action_uses_the_native_contract_with_its_direct_dependency() {
    let retained = native_graph_candidate(None, false).unwrap().unwrap();
    let base = packaging::boot_native_source::qemu_system_source_fixture()
        .unwrap()
        .selection();
    let limits = shared::resource_policy::ResourceLimits {
        handle_entries: 16,
        ..base.limits()
    };
    let mut owner = base.owner_policy();
    owner.limits = limits;
    let selection = shared::boot_native_source::BootNativeSourceSelection::new(
        owner,
        base.workspace_generation(),
        base.domain(),
        base.source_bytes(),
        base.action(),
        base.entry_contract(),
        limits,
        base.complete_selection_id(),
    )
    .unwrap();
    let catalog = Catalog::parse(retained.catalog()).unwrap();
    let binding = CatalogBinding::for_catalog(INPUT_STORE, &catalog).unwrap();
    let startup = input_startup(binding, 1, &[input_trusted_key()]);
    let scope = shared::caller_user_scope::UserScope {
        user: 11,
        workspace: selection.workspace(),
        generation: selection.workspace_generation(),
        clock_epoch: 1,
        expires: 1_000_000,
    };
    let collected =
        collect_user_action(input_selector(&startup), selection, &retained, scope, "run").unwrap();
    assert_eq!(collected.user_scope(), Some(scope));
    assert_eq!(collected.actions()[0].name, "run");
    let launch = collected.launch().unwrap();
    assert_eq!(launch.startup_contract.unwrap().bytes(), [0x77; 16]);
    assert_eq!((launch.process_self_slot, launch.namespace_slot), (0, 1));
    assert_eq!(launch.namespace_rights, shared::namespace::RIGHT_READ);
    assert_eq!(launch.sources.len(), 2);
    assert!(launch.initial_extras.is_empty());
    assert!(launch.providers.is_empty());
    assert!(launch.named_grants.is_empty());
    assert_eq!(
        collect_user_action(
            input_selector(&startup),
            selection,
            &retained,
            shared::caller_user_scope::UserScope {
                workspace: scope.workspace + 1,
                ..scope
            },
            "run"
        ),
        Err(Error::Body)
    );
}

pub(crate) fn native_graph_candidate_with_sequence(
    final_clock: Option<[u64; 3]>,
    fail_clear: bool,
    publication_sequence: u64,
) -> Result<Option<CollectedAssembly>, Error> {
    native_graph_candidate_with_approval(final_clock, fail_clear, publication_sequence, None)
}

/// Test transport producer uses an independently supplied approval before any receipt is
/// produced, while retaining the original collector and original immutable package inputs.
pub(crate) fn native_graph_candidate_with_approval(
    final_clock: Option<[u64; 3]>,
    fail_clear: bool,
    publication_sequence: u64,
    machine: Option<(
        &[u8],
        CatalogBinding,
        u64,
        &[shared::build_provenance::TrustedProvenanceKey],
        shared::boot_native_source::BootNativeSourceSelection,
    )>,
) -> Result<Option<CollectedAssembly>, Error> {
    use package_native_core::dependency_bindings::{
        ContentBinding, ContentProvider, DependencyBindings, PackageInput,
    };
    const PROVIDER_MANIFEST: &[u8] =
        include_bytes!("../../packaging/tests/fixtures/native-content/provider1.manifest");
    const PROVIDER_OBJECTS: [&[u8]; 2] = [
        INPUT_CONTENT[0],
        include_bytes!("../../packaging/tests/fixtures/native-content/provider1.elf"),
    ];
    const PROVIDER_PROOF: &[u8] =
        include_bytes!("../../packaging/tests/fixtures/native-provenance/provider1.provenance");
    let original = [
        PackageInput {
            manifest: INPUT_MANIFEST,
            objects: &INPUT_CONTENT,
            provenance: INPUT_PROVENANCE,
        },
        PackageInput {
            manifest: PROVIDER_MANIFEST,
            objects: &PROVIDER_OBJECTS,
            provenance: PROVIDER_PROOF,
        },
    ];
    let graph = DependencyBindings::check(
        &original,
        &[ContentBinding {
            consumer: 0,
            slot: 9,
            provider: Some(ContentProvider {
                node: 1,
                export: 0,
                executable: Some(0),
            }),
        }],
        &[],
        1,
        &[input_trusted_key()],
    )
    .unwrap();
    let generated_catalog = packaging::bootstrap_catalog::build(
        &graph,
        &[packaging::bootstrap_catalog::ActionSeed {
            name: "run",
            node: 0,
            entry: 0,
            executable: 0,
        }],
    )
    .unwrap();
    let source = packaging::boot_native_source::qemu_system_source_fixture().unwrap();
    let fixture_keys = [input_trusted_key()];
    let (catalog, expected, epoch, keys, selection) =
        if let Some((catalog, binding, epoch, keys, selection)) = machine {
            binding.check_catalog(binding.store_id(), catalog).unwrap();
            (catalog.to_vec(), binding, epoch, keys, selection)
        } else {
            let expected = CatalogBinding::for_catalog(
                INPUT_STORE,
                &shared::bootstrap_catalog::Catalog::parse(&generated_catalog).unwrap(),
            )
            .unwrap();
            (
                generated_catalog,
                expected,
                1,
                fixture_keys.as_slice(),
                source.selection(),
            )
        };
    let expected_catalog = catalog.clone();
    let fixtures = [
        input_fixture(),
        input_fixture_with_bytes(
            PROVIDER_MANIFEST,
            &PROVIDER_OBJECTS,
            PROVIDER_PROOF.to_vec(),
        ),
    ];
    let mut observation =
        receipt::Observation::parse(fixtures[0].expected, &fixtures[0].observation).unwrap();
    observation.store_id = expected.store_id();
    observation.action_count = shared::bootstrap_catalog::Catalog::parse(&catalog)
        .unwrap()
        .action_count() as u16;
    observation.object_id = expected.object_id();
    observation.commitment = expected.commitment();
    observation.byte_length = expected.byte_length();
    observation.node_count = 2;
    for (node, fixture) in observation.nodes.iter_mut().zip(&fixtures) {
        *node = receipt::NodePublication {
            revision: fixture.revision,
            winner_record_id: fixture.record_id,
            ref_sequence: publication_sequence,
        };
    }
    let mut described = vec![0; receipt::MAX_OBSERVATION_BYTES];
    let n = observation.encode(&mut described).unwrap();
    described.truncate(n);
    let mut responses = vec![
        Response {
            request: receipt::Request::DescribeCatalog {
                buffer_offset: 0,
                buffer: BUFFER,
            },
            envelope: envelope(receipt::Status::Success, described.len() as u64),
            body: described,
        },
        input_range_response(
            range_request(0, catalog.len() as u64),
            catalog.len() as u64,
            catalog,
        ),
    ];
    for fixture in &fixtures {
        responses.extend(package_input_responses(fixture).into_iter().skip(2));
    }
    let mut page = Page([0; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(owner, responses);
    let startup = input_startup(expected, epoch, keys);
    let mut scratch = vec![0; shared::package_record::MAX_BYTES];
    scratch[..source.bytes().len()].copy_from_slice(source.bytes());
    let mut bindings = vec![];
    let result = unsafe {
        check_package_graph_with(
            input_selector(&startup),
            Some(selection),
            PROCESS,
            CLOCK,
            ENDPOINT,
            BUFFER,
            owner,
            1_000_000,
            &mut scratch,
            &mut |end| {
                bindings.push(end);
                if end.is_none() && fail_clear {
                    return Err(KernelCallError::Kernel(KernelStatus::WrongState));
                }
                Ok(())
            },
            &mut |call| {
                if let Some(words) = final_clock {
                    if fake.responses.is_empty()
                        && fake.active.is_none()
                        && matches!(decode_request(call.call() as u64, call.words()).unwrap(),
                            DecodedKernelRequest::CapInvoke(cap) if cap.target == CLOCK
                                && cap.control.operation() == CLOCK_OPERATION_NOW)
                    {
                        return Ok(KernelCallSuccess { words });
                    }
                }
                fake.run(call)
            },
        )
    };
    assert!(fake.responses.is_empty());
    assert!(fake.active.is_none());
    assert_eq!(bindings.len(), 2);
    assert!(bindings[0].is_some());
    assert_eq!(bindings[1], None);
    assert!(fake.waits.iter().all(|end| Some(*end) == bindings[0]));
    if let Ok(Some(candidate)) = &result {
        // The IPC owner window and original sink have been dropped/cleared. Full inputs
        // survive as original private bytes, including mappings outside the manifest.
        assert_eq!(candidate.catalog(), expected_catalog);
        let catalog = expected
            .check_catalog(expected.store_id(), candidate.catalog())
            .unwrap();
        assert_eq!(candidate.packages().len(), catalog.forest().node_count());
        for (index, (package, fixture)) in candidate.packages().iter().zip(&fixtures).enumerate() {
            assert_eq!(package.record(), fixture.record);
            assert_eq!(package.objects(), fixture.content);
            assert_eq!(package.provenance(), fixture.provenance);
            let record = shared::package_record::PackageRecord::parse(package.record()).unwrap();
            assert_eq!(
                record.manifest().revision_digest(),
                catalog.forest().node(index).unwrap().revision()
            );
            assert_eq!(
                shared::raw_store::raw_store_object_id(package.record()),
                fixture.record_id
            );
            assert_ne!(package.record().as_ptr(), fixture.record.as_ptr());
            for (actual, original) in package.objects().iter().zip(&fixture.content) {
                assert_ne!(actual.as_ptr(), original.as_ptr());
            }
        }
    }
    result
}

#[test]
fn package_graph_reconstructs_original_two_node_native_closure_under_one_end() {
    let candidate = native_graph_candidate(None, false).unwrap().unwrap();
    let original = packaging::boot_native_source::qemu_system_source_fixture().unwrap();
    assert_eq!(candidate.source(), original.bytes());
    let record = shared::native_assembly::NativeAssemblyRecord::parse(candidate.record()).unwrap();
    record.check_source(candidate.source()).unwrap();
    record
        .check_action_source(original.selection().action())
        .unwrap();
    assert_eq!(record.publication_count(), 2);
    for index in 0..2 {
        assert_eq!(record.publication(index).unwrap().ref_sequence, 19);
    }
}

#[test]
fn private_candidate_cannot_escape_final_clock_failure_or_failed_mm_outer_clear() {
    assert_eq!(
        native_graph_candidate(Some([1_000_100, 1, 0]), false),
        Err(Error::Kernel(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
        )))
    );
    assert_eq!(
        native_graph_candidate(Some([100, 2, 0]), false),
        Err(Error::Kernel(KernelCallError::Kernel(
            KernelStatus::ClockEpochMismatch
        )))
    );
    assert_eq!(
        native_graph_candidate(None, true),
        Err(Error::Kernel(KernelCallError::Kernel(
            KernelStatus::WrongState
        )))
    );
}

#[test]
fn package_graph_rejects_signature_valid_consumer_without_required_provider() {
    // The original transport/signature-only check accepts these complete consistent bytes.
    // The full graph must reject the missing required content edge after every range is read.
    let fixture = input_fixture();
    let mut page = Page([0; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(owner, package_input_responses(&fixture));
    let startup = input_startup(fixture.expected, 1, &[input_trusted_key()]);
    let mut scratch = vec![0; shared::package_record::MAX_BYTES];
    let mut bindings = vec![];
    let result = unsafe {
        check_package_graph_with(
            input_selector(&startup),
            None,
            PROCESS,
            CLOCK,
            ENDPOINT,
            BUFFER,
            owner,
            1_000_000,
            &mut scratch,
            &mut |end| {
                bindings.push(end);
                Ok(())
            },
            &mut |call| fake.run(call),
        )
    };
    assert_eq!(result, Err(Error::Body));
    assert!(fake.responses.is_empty());
    assert!(fake.active.is_none());
    assert_eq!(bindings.len(), 2);
    assert_eq!(bindings[1], None);
}

#[test]
fn package_graph_cannot_replace_an_existing_allocator_outer_binding() {
    let fixture = input_fixture();
    let mut page = Page([0; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(owner, package_input_responses(&fixture));
    let startup = input_startup(fixture.expected, 1, &[input_trusted_key()]);
    let mut scratch = vec![0xa5; shared::package_record::MAX_BYTES];
    let mut bindings = vec![];
    let result = unsafe {
        check_package_graph_with(
            input_selector(&startup),
            Some(
                packaging::boot_native_source::qemu_system_source_fixture()
                    .unwrap()
                    .selection(),
            ),
            PROCESS,
            CLOCK,
            ENDPOINT,
            BUFFER,
            owner,
            1_000_000,
            &mut scratch,
            &mut |end| {
                bindings.push(end);
                Err(KernelCallError::Kernel(KernelStatus::WrongState))
            },
            &mut |call| fake.run(call),
        )
    };
    assert_eq!(
        result,
        Err(Error::Kernel(KernelCallError::Kernel(
            KernelStatus::WrongState
        )))
    );
    assert_eq!(bindings.len(), 1);
    assert!(bindings[0].is_some());
    assert_eq!(fake.events, vec![Clock]);
    assert!(scratch.iter().all(|b| *b == 0xa5));
}

#[test]
fn selected_source_copy_failure_clears_only_its_successful_outer_binding() {
    let fixture = input_fixture();
    let source = packaging::boot_native_source::qemu_system_source_fixture().unwrap();
    let mut page = Page([0; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(owner, package_input_responses(&fixture));
    let startup = input_startup(fixture.expected, 1, &[input_trusted_key()]);
    let mut scratch = vec![0xa5; shared::package_record::MAX_BYTES];
    let mut bindings = vec![];
    let result = unsafe {
        check_package_graph_with(
            input_selector(&startup),
            Some(source.selection()),
            PROCESS,
            CLOCK,
            ENDPOINT,
            BUFFER,
            owner,
            1_000_000,
            &mut scratch,
            &mut |end| {
                bindings.push(end);
                Ok(())
            },
            &mut |call| fake.run(call),
        )
    };
    assert_eq!(result, Err(Error::Body));
    assert_eq!(bindings.len(), 2);
    assert!(bindings[0].is_some());
    assert_eq!(bindings[1], None);
    assert_eq!(fake.events, vec![Clock]);
    assert!(scratch.iter().all(|b| *b == 0xa5));
}

#[test]
fn selected_source_uses_revision_association_and_checks_exact_action_entry_and_limits() {
    use package_native_core::dependency_bindings::{
        ContentBinding, ContentProvider, DependencyBindings, PackageInput,
    };
    use shared::boot_native_source::BootNativeSourceSelection;
    const PROVIDER_OBJECTS: [&[u8]; 2] = [
        INPUT_CONTENT[0],
        include_bytes!("../../packaging/tests/fixtures/native-content/provider1.elf"),
    ];
    let mut packages = [
        PackageInput {
            manifest: INPUT_MANIFEST,
            objects: &INPUT_CONTENT,
            provenance: INPUT_PROVENANCE,
        },
        PackageInput {
            manifest: include_bytes!(
                "../../packaging/tests/fixtures/native-content/provider1.manifest"
            ),
            objects: &PROVIDER_OBJECTS,
            provenance: include_bytes!(
                "../../packaging/tests/fixtures/native-provenance/provider1.provenance"
            ),
        },
    ];
    let keys = [input_trusted_key()];
    let graph = DependencyBindings::check(
        &packages,
        &[ContentBinding {
            consumer: 0,
            slot: 9,
            provider: Some(ContentProvider {
                node: 1,
                export: 0,
                executable: Some(0),
            }),
        }],
        &[],
        1,
        &keys,
    )
    .unwrap();
    // Catalog anchors the provider first, unlike the selected consumer-first source.
    let catalog = graph.dependency_forest(&[1, 0]).unwrap();
    let catalog = shared::dependency_forest::DependencyForest::parse(catalog.as_bytes()).unwrap();
    packages.swap(0, 1);
    let fixture = packaging::boot_native_source::qemu_system_source_fixture().unwrap();
    let base = fixture.selection();
    let source =
        package_native_core::native_deployment_bindings::WorkspaceSelectionProjection::parse(
            fixture.bytes(),
        )
        .unwrap();
    assert_ne!(
        catalog.node(0).unwrap().revision(),
        source.forest().node(0).unwrap().revision()
    );
    let check = |selection, bytes: &[u8]| {
        let rows: Vec<_> = (0..catalog.node_count())
            .map(|i| {
                let revision = catalog.node(i).unwrap().revision();
                receipt::NodePublication {
                    revision,
                    winner_record_id: revision,
                    ref_sequence: 19,
                }
            })
            .collect();
        let record = collect_assembly_record(INPUT_STORE, selection, bytes, &rows)?;
        check_selected_source(
            selection,
            INPUT_STORE,
            bytes,
            &record,
            &catalog,
            &packages,
            1,
            &keys,
        )
        .map(|_| ())
    };
    assert_eq!(check(base, fixture.bytes()), Ok(()));
    let variant = |bytes: &[u8], name, entry, limits| {
        BootNativeSourceSelection::new(
            base.owner_policy(),
            base.workspace_generation(),
            base.domain(),
            bytes.len() as u64,
            shared::native_action::NativeActionReference {
                source_object_id: shared::raw_store::raw_store_object_id(bytes),
                name,
                ..base.action()
            },
            entry,
            limits,
            base.complete_selection_id(),
        )
        .unwrap()
    };
    assert_eq!(
        check(
            variant(
                fixture.bytes(),
                "missing",
                base.entry_contract(),
                base.limits()
            ),
            fixture.bytes()
        ),
        Err(Error::Body)
    );
    assert_eq!(
        check(
            variant(
                fixture.bytes(),
                "run",
                shared::startup_abi::EntryContractId::new([0x61; 16]).unwrap(),
                base.limits()
            ),
            fixture.bytes()
        ),
        Err(Error::Body)
    );
    let limits = shared::resource_policy::ResourceLimits {
        virtual_pages: 7,
        preserve_pages: 7,
        resident_pages: 7,
        ..base.limits()
    };
    assert_eq!(
        check(
            variant(fixture.bytes(), "run", base.entry_contract(), limits),
            fixture.bytes()
        ),
        Err(Error::Body)
    );

    // Keep source ObjectId approval exact while supplying a wrong namespace owner or a
    // claimed nonempty state selection. The original complete namespace gate must reject.
    let namespace = source.local_instances()[0].namespace;
    let at = namespace.as_ptr() as usize - fixture.bytes().as_ptr() as usize;
    let empty_external = package_native_core::external_views::ExternalViews::check(&[]).unwrap();
    let parsed = package_native_core::namespace_bindings::NamespaceProjection::parse(
        namespace,
        &empty_external,
    )
    .unwrap();
    let state_at = parsed.state_projection().as_ptr() as usize - fixture.bytes().as_ptr() as usize;
    for offset in [at + 3, state_at] {
        let mut bytes = fixture.bytes().to_vec();
        bytes[offset] = 2;
        assert_eq!(
            check(
                variant(&bytes, "run", base.entry_contract(), base.limits()),
                &bytes
            ),
            Err(Error::Body)
        );
    }
    let self_revision = shared::package_manifest::PackageManifest::parse(INPUT_MANIFEST)
        .unwrap()
        .revision_digest();
    let revision_at = namespace
        .windows(32)
        .position(|w| w == self_revision)
        .unwrap();
    let mut wrong_content = fixture.bytes().to_vec();
    wrong_content[at + revision_at] ^= 1;
    assert_eq!(
        check(
            variant(&wrong_content, "run", base.entry_contract(), base.limits()),
            &wrong_content
        ),
        Err(Error::Body)
    );

    // A valid catalog can choose the other signed RuntimeCode provider. It cannot satisfy
    // the independently selected source's missing provider1 revision by ordinal or alias.
    const OTHER_OBJECTS: [&[u8]; 2] = [
        INPUT_CONTENT[0],
        include_bytes!("../../packaging/tests/fixtures/native-content/provider2.elf"),
    ];
    let other = [
        PackageInput {
            manifest: INPUT_MANIFEST,
            objects: &INPUT_CONTENT,
            provenance: INPUT_PROVENANCE,
        },
        PackageInput {
            manifest: include_bytes!(
                "../../packaging/tests/fixtures/native-content/provider2.manifest"
            ),
            objects: &OTHER_OBJECTS,
            provenance: include_bytes!(
                "../../packaging/tests/fixtures/native-provenance/provider2.provenance"
            ),
        },
    ];
    let other_graph = DependencyBindings::check(
        &other,
        &[ContentBinding {
            consumer: 0,
            slot: 9,
            provider: Some(ContentProvider {
                node: 1,
                export: 0,
                executable: Some(0),
            }),
        }],
        &[],
        1,
        &keys,
    )
    .unwrap();
    let other_forest = other_graph.dependency_forest(&[0]).unwrap();
    let other_forest =
        shared::dependency_forest::DependencyForest::parse(other_forest.as_bytes()).unwrap();
    assert_eq!(
        check_selected_source(
            base,
            INPUT_STORE,
            fixture.bytes(),
            &collect_assembly_record(
                INPUT_STORE,
                base,
                fixture.bytes(),
                &(0..source.forest().node_count())
                    .map(|i| {
                        let revision = source.forest().node(i).unwrap().revision();
                        receipt::NodePublication {
                            revision,
                            winner_record_id: revision,
                            ref_sequence: 19,
                        }
                    })
                    .collect::<Vec<_>>()
            )
            .unwrap(),
            &other_forest,
            &other,
            1,
            &keys
        )
        .map(|_| ()),
        Err(Error::Body)
    );

    // Direct object targets need no ExternalViews descriptor. They must still be rejected
    // by the independently approved empty external set, for both data and named mounts.
    use package_native_core::external_views::MountTarget;
    use shared::assembly_data_grant as dg;
    let target = MountTarget::Object {
        grant: dg::DataGrantChoice {
            source_workspace: 2,
            source_deployment: "storage",
            grant: 1,
            owner: dg::Owner::Workspace { workspace: 1 },
            subject: dg::PrincipalRef::User(11),
            target_workspace: 1,
            target_deployment: "app",
            object: 1,
            kind: dg::ObjectKind::File,
            directory_rights: 0,
            file_rights: dg::file::READ,
            stream_rights: 0,
            delegation_depth: 0,
            lifetime: dg::Lifetime::Session,
            max_lease_ticks: 1,
        },
        charge: dg::Owner::Workspace { workspace: 1 },
    };
    let encoded = empty_external.target_projection(&target).unwrap();
    for data in [true, false] {
        let mut changed = namespace.to_vec();
        assert_eq!(&changed[changed.len() - 4..], &[0; 4]);
        let length = changed.len();
        if data {
            changed.truncate(length - 4);
            changed.extend_from_slice(&1u16.to_le_bytes());
            changed.push(2); // Workspace owner, same original 17-byte owner codec.
            changed.extend_from_slice(&1u64.to_le_bytes());
            changed.extend_from_slice(&0u64.to_le_bytes());
            changed.extend_from_slice(&0u16.to_le_bytes()); // Empty relative path.
            changed.extend_from_slice(&encoded);
            changed.extend_from_slice(&0u16.to_le_bytes()); // No named mounts.
        } else {
            changed.truncate(length - 2);
            changed.extend_from_slice(&1u16.to_le_bytes());
            changed.extend_from_slice(&6u16.to_le_bytes());
            changed.extend_from_slice(b"object");
            changed.extend_from_slice(&encoded);
        }
        let parsed = package_native_core::namespace_bindings::NamespaceProjection::parse(
            &changed,
            &empty_external,
        )
        .unwrap();
        assert!(parsed.has_external_bindings());
        let mut bytes = fixture.bytes().to_vec();
        let replacement = [changed.len().to_le_bytes().as_slice(), changed.as_slice()].concat();
        bytes.splice(at - 8..at + namespace.len(), replacement);
        assert_eq!(
            check(
                variant(&bytes, "run", base.entry_contract(), base.limits()),
                &bytes
            ),
            Err(Error::Body)
        );
    }
}

#[test]
fn package_inputs_verify_every_slot_under_independent_current_policy() {
    use ed25519_dalek::{Signer, SigningKey};
    use shared::build_provenance::*;
    let extra = SigningKey::from_bytes(&[0x9a; 32]);
    let extra_key =
        TrustedProvenanceKey::from_public_key(extra.verifying_key().to_bytes()).unwrap();
    let mut keys = [input_trusted_key(), extra_key];
    keys.sort_by_key(|key| key.key_id());
    let payload = BuildProvenanceView::parse(INPUT_PROVENANCE)
        .unwrap()
        .payload();
    let signed = |payload| {
        let prefix = encode_build_provenance_signed_prefix(payload, extra_key.key_id()).unwrap();
        encode_build_provenance_attestation(prefix, extra.sign(&prefix).to_bytes()).unwrap()
    };
    let second = signed(payload);
    let mut slots = [INPUT_PROVENANCE.to_vec(), second.to_vec()];
    slots.sort();
    let check = |slots: &[Vec<u8>], epoch, keys: &[TrustedProvenanceKey]| {
        let fixture = input_fixture_with_provenance(slots.concat());
        let mut page = Page([0; WINDOW_BYTES]);
        let owner = page.0.as_mut_ptr();
        let mut destination = vec![0; shared::package_record::MAX_BYTES];
        let mut fake = Fake::new(owner, package_input_responses(&fixture));
        let startup = input_startup(fixture.expected, epoch, keys);
        let result = unsafe {
            check_package_inputs_with(
                input_selector(&startup),
                PROCESS,
                CLOCK,
                ENDPOINT,
                BUFFER,
                owner,
                1_000_000,
                &mut destination,
                &mut |call| fake.run(call),
            )
        };
        // Publication/record/content/proof hashes are consistent even in negative controls.
        assert!(fake.responses.is_empty());
        assert!(fake.active.is_none());
        result
    };
    check(&slots, 1, &keys).unwrap();
    assert_eq!(
        check(&slots, 2, &keys),
        Err(Error::Provenance(
            BuildProvenanceError::TrustPolicyEpochMismatch
        ))
    );
    assert_eq!(
        check(&slots, 1, &[input_trusted_key()]),
        Err(Error::Provenance(BuildProvenanceError::UnknownSigningKey))
    );
    let mut wrong_epoch = payload;
    wrong_epoch.trust_policy_epoch += 1;
    let mut wrong_revision = payload;
    wrong_revision.package_revision_digest[0] ^= 1;
    for (bad, error) in [
        (
            signed(wrong_epoch),
            BuildProvenanceError::TrustPolicyEpochMismatch,
        ),
        (
            signed(wrong_revision),
            BuildProvenanceError::PackageRevisionMismatch,
        ),
        (
            {
                let mut bad = second;
                bad[BUILD_PROVENANCE_SIGNATURE_OFFSET] ^= 1;
                bad
            },
            BuildProvenanceError::SignatureMismatch,
        ),
    ] {
        let mut changed = [INPUT_PROVENANCE.to_vec(), bad.to_vec()];
        changed.sort();
        assert_eq!(check(&changed, 1, &keys), Err(Error::Provenance(error)));
    }
    assert_eq!(
        check(&[slots[0].clone(), slots[0].clone()], 1, &keys),
        Err(Error::Body)
    );
    slots.reverse();
    assert_eq!(check(&slots, 1, &keys), Err(Error::Body));
}

#[test]
fn package_input_noncanonical_policy_key_id_stops_before_any_kernel_call() {
    let fixture = input_fixture();
    let mut startup = input_startup(fixture.expected, 1, &[input_trusted_key()]);
    startup[shared::startup_abi::STARTUP_DATA_HEADER_BYTES
        + shared::startup_abi::ASSEMBLER_PROVISIONING_PREFIX_BYTES
        + 16] ^= 1;
    let mut page = Page([0; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut destination = vec![0xa5; shared::package_record::MAX_BYTES];
    let mut fake = Fake::new(owner, Vec::new());
    let result = unsafe {
        check_package_inputs_with(
            input_selector(&startup),
            PROCESS,
            CLOCK,
            ENDPOINT,
            BUFFER,
            owner,
            1_000_000,
            &mut destination,
            &mut |call| fake.run(call),
        )
    };
    assert_eq!(result, Err(Error::Body));
    assert!(fake.events.is_empty());
    assert!(destination.iter().all(|byte| *byte == 0xa5));
}

#[test]
fn package_input_content_and_provenance_hash_mismatches_are_rejected() {
    for provenance in [false, true] {
        let fixture = input_fixture();
        let mut responses = package_input_responses(&fixture);
        let target = responses
            .iter_mut()
            .find(|response| match response.request {
                receipt::Request::ReadContentRange {
                    object_index: 0,
                    content_offset: 0,
                    ..
                } => !provenance,
                receipt::Request::ReadProvenanceRange {
                    provenance_offset: 0,
                    ..
                } => provenance,
                _ => false,
            })
            .unwrap();
        target.body[0] ^= 1;
        let mut page = Page([0; WINDOW_BYTES]);
        let owner = page.0.as_mut_ptr();
        let mut destination = vec![0; shared::package_record::MAX_BYTES];
        let mut fake = Fake::new(owner, responses);

        assert_eq!(
            check_inputs(fixture.expected, &mut destination, owner, &mut fake),
            Err(Error::Body),
            "mutated {} bytes must fail their manifest hash",
            if provenance { "provenance" } else { "content" },
        );
    }
}

#[test]
fn package_input_publication_record_id_must_match_the_original_record_encoding() {
    let fixture = input_fixture();
    let mut responses = package_input_responses(&fixture);
    let observation = receipt::Observation::parse(fixture.expected, &fixture.observation).unwrap();
    let mut tampered = observation;
    tampered.nodes[0].winner_record_id[0] ^= 1;
    let mut bytes = vec![0; receipt::MAX_OBSERVATION_BYTES];
    let written = tampered.encode(&mut bytes).unwrap();
    bytes.truncate(written);
    responses[0].body = bytes;
    responses[0].envelope = envelope(receipt::Status::Success, written as u64);
    let mut page = Page([0; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut destination = vec![0; shared::package_record::MAX_BYTES];
    let mut fake = Fake::new(owner, responses);

    assert_eq!(
        check_inputs(fixture.expected, &mut destination, owner, &mut fake),
        Err(Error::Body)
    );
    assert_eq!(
        fake.events.iter().filter(|event| **event == Start).count(),
        3
    );
    assert_ne!(fixture.record_id, tampered.nodes[0].winner_record_id);
}

#[test]
fn package_input_rejects_a_content_total_that_drifts_between_fragments() {
    let fixture = input_fixture();
    let mut responses = package_input_responses(&fixture);
    let drift_index = responses
        .iter()
        .position(|response| {
            matches!(
                response.request,
                receipt::Request::ReadContentRange {
                    object_index: 1,
                    content_offset,
                    ..
                } if content_offset == INPUT_FRAGMENT_BYTES as u64
            )
        })
        .unwrap();
    responses[drift_index].envelope.inline_words[0] += 1;
    let mut page = Page([0; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut destination = vec![0; shared::package_record::MAX_BYTES];
    let mut fake = Fake::new(owner, responses);

    assert_eq!(
        check_inputs(fixture.expected, &mut destination, owner, &mut fake),
        Err(Error::Body)
    );
    assert_eq!(
        fake.events.iter().filter(|event| **event == Start).count(),
        drift_index + 1
    );
}

#[test]
fn package_input_epoch_change_or_deadline_expiry_stops_before_a_new_start() {
    for (clock_script, expected_error) in [
        (
            vec![[100, 1, 0], [200, 1, 0], [400, 2, 0]],
            Error::Kernel(KernelCallError::Kernel(KernelStatus::ClockEpochMismatch)),
        ),
        (
            vec![[100, 1, 0], [200, 1, 0], [12445, 1, 0]],
            Error::Kernel(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)),
        ),
    ] {
        let fixture = input_fixture();
        let mut responses = package_input_responses(&fixture);
        responses.truncate(1);
        let mut page = Page([0; WINDOW_BYTES]);
        let owner = page.0.as_mut_ptr();
        let mut destination = vec![0; shared::package_record::MAX_BYTES];
        let mut fake = Fake::new(owner, responses);
        let mut clock_index = 0;
        let startup = input_startup(fixture.expected, 1, &[input_trusted_key()]);
        let result = unsafe {
            check_package_inputs_with(
                input_selector(&startup),
                PROCESS,
                CLOCK,
                ENDPOINT,
                BUFFER,
                owner,
                12345,
                &mut destination,
                &mut |call| {
                    let decoded = decode_request(call.call() as u64, call.words()).unwrap();
                    let result = fake.run(call)?;
                    if matches!(decoded, DecodedKernelRequest::CapInvoke(cap)
                        if cap.target == CLOCK && cap.control.operation() == CLOCK_OPERATION_NOW)
                    {
                        let words = clock_script[clock_index];
                        clock_index += 1;
                        Ok(KernelCallSuccess { words })
                    } else {
                        Ok(result)
                    }
                },
            )
        };
        assert_eq!(result, Err(expected_error));
        assert_eq!(
            fake.events.iter().filter(|event| **event == Start).count(),
            1
        );
        assert_eq!(fake.events.last(), Some(&Clock));
    }
}

#[test]
fn held_source_observation_compares_every_binding_field_and_discards_failed_output() {
    use shared::sealed_object::{
        ContentBinding, Observation, OBSERVATION_BYTES, SOURCE_OPERATION_READ_OBSERVATION,
    };
    let expected = ContentBinding {
        store_id: [1; 32],
        publication: receipt::NodePublication {
            revision: [2; 32],
            winner_record_id: [3; 32],
            ref_sequence: 4,
        },
        trust_epoch: 5,
        object_index: 0,
        kind: shared::package_manifest::ObjectKind::NativeElf,
        object_hash: [6; 32],
        byte_length: 4097,
        maximum_permissions: shared::sealed_object::PERMISSION_READ,
    };
    let source = RawHandle::new(11, 2, HandleType::Source).unwrap();
    let deadline = AbsoluteDeadline::new(300, 5);
    for case in 0..16 {
        let mut content = expected;
        match case {
            1 => content.store_id[0] ^= 1,
            2 => content.publication.revision[0] ^= 1,
            3 => content.publication.winner_record_id[0] ^= 1,
            4 => content.publication.ref_sequence += 1,
            5 => content.trust_epoch += 1,
            6 => content.object_index += 1,
            7 => content.kind = shared::package_manifest::ObjectKind::Content,
            8 => content.object_hash[0] ^= 1,
            9 => content.byte_length += 1,
            10 => content.maximum_permissions = shared::sealed_object::PERMISSION_READ_EXECUTE,
            _ => {}
        }
        let mut encoded = [0; OBSERVATION_BYTES];
        Observation {
            content,
            seal_generation: 17,
        }
        .encode(&mut encoded)
        .unwrap();
        if case == 11 {
            encoded[192..].fill(0);
        }
        let mut calls = 0;
        let result = unsafe {
            check_source_observation_with(expected, source, deadline, &mut |call| {
                calls += 1;
                let DecodedKernelRequest::CapInvoke(request) =
                    decode_request(call.call() as u64, call.words()).unwrap()
                else {
                    panic!("one intrinsic call");
                };
                assert_eq!(request.target, source);
                assert_eq!(
                    request.control.operation(),
                    SOURCE_OPERATION_READ_OBSERVATION
                );
                assert_eq!(request.deadline, deadline);
                assert_eq!(request.inline_words[1], OBSERVATION_BYTES as u64);
                // Only the test executor writes this live exclusive output; it is opaque on failure.
                core::slice::from_raw_parts_mut(
                    request.inline_words[0] as *mut u8,
                    OBSERVATION_BYTES,
                )
                .copy_from_slice(&encoded);
                match case {
                    12 => Err(KernelCallError::Kernel(KernelStatus::InvalidUserBuffer)),
                    13 => Err(KernelCallError::UnknownKernelStatus(u64::MAX)),
                    14 => Ok(KernelCallSuccess { words: [199, 0, 0] }),
                    15 => Ok(KernelCallSuccess { words: [200, 0, 1] }),
                    _ => Ok(KernelCallSuccess { words: [200, 0, 0] }),
                }
            })
        };
        let want = match case {
            0 => Ok(()),
            1..=11 => Err(Error::Body),
            12 => Err(Error::Kernel(KernelCallError::Kernel(
                KernelStatus::InvalidUserBuffer,
            ))),
            13 => Err(Error::Kernel(KernelCallError::UnknownKernelStatus(
                u64::MAX,
            ))),
            _ => Err(Error::Kernel(KernelCallError::NonCanonicalSuccess)),
        };
        assert_eq!(result, want, "binding or output boundary {case}");
        assert_eq!(calls, 1);
    }
}

#[test]
fn held_source_content_hashes_all_page_local_fragments_and_discards_failures() {
    let bytes: Vec<u8> = (0..4233).map(|n| (n % 251) as u8).collect();
    let expected = shared::sealed_object::ContentBinding {
        store_id: [1; 32],
        publication: receipt::NodePublication {
            revision: [2; 32],
            winner_record_id: [3; 32],
            ref_sequence: 4,
        },
        trust_epoch: 5,
        object_index: 0,
        kind: shared::package_manifest::ObjectKind::NativeElf,
        object_hash: shared::package_manifest::object_hash(&bytes),
        byte_length: bytes.len() as u64,
        maximum_permissions: shared::sealed_object::PERMISSION_READ,
    };
    let source = RawHandle::new(11, 2, HandleType::Source).unwrap();
    let end = AbsoluteDeadline::new(300, 5);
    for case in 0..5 {
        let mut offsets = Vec::new();
        let result = unsafe {
            check_source_content_with(expected, source, end, &mut |call| {
                let DecodedKernelRequest::CapInvoke(request) =
                    decode_request(call.call() as u64, call.words()).unwrap()
                else {
                    panic!("typed Source read only");
                };
                assert_eq!(request.target, source);
                assert_eq!(request.deadline, end);
                assert_eq!(
                    request.control.operation(),
                    shared::sealed_object::SOURCE_OPERATION_READ_CONTENT
                );
                let (offset, length) =
                    shared::sealed_object::content_read_range(request.inline_words[1]);
                assert!(length <= 480 && offset % 4096 + length as u64 <= 4096);
                offsets.push(offset);
                let out =
                    core::slice::from_raw_parts_mut(request.inline_words[0] as *mut u8, length);
                out.copy_from_slice(&bytes[offset as usize..offset as usize + length]);
                match case {
                    1 => {
                        out[0] ^= 1;
                        Ok(KernelCallSuccess {
                            words: [length as u64, 0, 0],
                        })
                    }
                    2 => Err(KernelCallError::Kernel(KernelStatus::InvalidUserBuffer)),
                    3 => Ok(KernelCallSuccess {
                        words: [length as u64 - 1, 0, 0],
                    }),
                    4 => Ok(KernelCallSuccess {
                        words: [length as u64, 0, 1],
                    }),
                    _ => Ok(KernelCallSuccess {
                        words: [length as u64, 0, 0],
                    }),
                }
            })
        };
        assert_eq!(
            result,
            match case {
                0 => Ok(()),
                1 => Err(Error::Body),
                2 => Err(Error::Kernel(KernelCallError::Kernel(
                    KernelStatus::InvalidUserBuffer
                ))),
                _ => Err(Error::Kernel(KernelCallError::NonCanonicalSuccess)),
            }
        );
        if case <= 1 {
            assert_eq!(
                offsets,
                [0, 480, 960, 1440, 1920, 2400, 2880, 3360, 3840, 4096]
            );
        } else {
            assert_eq!(offsets, [0]);
        }
    }
}

#[test]
fn namespace_reads_use_checked_node_and_retained_package_locator_for_duplicate_bytes() {
    use package_native_core::dependency_bindings::{
        ContentBinding, ContentProvider, DependencyBindings, PackageInput,
    };
    let candidate = native_graph_candidate(None, false).unwrap().unwrap();
    let originals = candidate.packages();
    // Build the same immutable graph from the original OwnedPackage contents. The borrowed
    // object slice array is test-local; only checked graph ordinals enter the namespace view.
    let object_slices: Vec<Vec<&[u8]>> = originals
        .iter()
        .map(|package| package.objects().iter().map(Vec::as_slice).collect())
        .collect();
    let inputs: Vec<_> = originals
        .iter()
        .enumerate()
        .map(|(index, package)| PackageInput {
            manifest: shared::package_record::PackageRecord::parse(package.record())
                .unwrap()
                .manifest_bytes(),
            objects: &object_slices[index],
            provenance: package.provenance(),
        })
        .collect();
    let graph = DependencyBindings::check(
        &inputs,
        &[ContentBinding {
            consumer: 0,
            slot: 9,
            provider: Some(ContentProvider {
                node: 1,
                export: 0,
                executable: Some(0),
            }),
        }],
        &[],
        1,
        &[input_trusted_key()],
    )
    .unwrap();
    let mounts = graph.content_mounts(0).unwrap();
    let clone_package = |package: &OwnedPackage| package.clone();
    // An equal self package appears earlier. The same-checker node->package locator selects
    // the exact retained occurrence, even after the catalog's order differs from source order.
    let retained = [
        clone_package(&originals[0]),
        clone_package(&originals[1]),
        clone_package(&originals[0]),
    ];
    assert!(alloc::rc::Rc::ptr_eq(
        &originals[0].record,
        &retained[0].record
    ));
    assert!(alloc::rc::Rc::ptr_eq(
        &originals[0].objects,
        &retained[0].objects
    ));
    assert!(alloc::rc::Rc::ptr_eq(
        &originals[0].provenance,
        &retained[0].provenance
    ));
    assert_eq!(retained[0].record(), originals[0].record());
    assert_eq!(retained[0].objects(), originals[0].objects());
    assert_eq!(retained[0].provenance(), originals[0].provenance());
    let view =
        crate::assembler_namespace::NamespaceContentView::from_checked(&mounts, &[2, 1]).unwrap();
    for (path, source_node, retained_index, object_path) in [
        ("/app/program/app", 0usize, 2usize, "program/app"),
        (
            "/deps/answer/lib/answer.so",
            1usize,
            1usize,
            "lib/answer.so",
        ),
    ] {
        let record =
            shared::package_record::PackageRecord::parse(originals[source_node].record()).unwrap();
        let manifest = record.manifest();
        let object_index = (0..manifest.counts()[0])
            .find(|&index| manifest.object(index).unwrap().path == object_path)
            .unwrap();
        let expected = &retained[retained_index].objects()[object_index];
        let (actual, eof) = view.read(&retained, path, 0, 64).unwrap();
        assert_eq!(actual, &expected[..64]);
        assert!(core::ptr::eq(actual.as_ptr(), expected.as_ptr()));
        assert_eq!(eof, expected.len() == 64);
        let (last, eof) = view
            .read(&retained, path, expected.len() as u64, 64)
            .unwrap();
        assert!(last.is_empty());
        assert!(eof);
    }
    for hidden in [
        "/deps/answer/program/app",
        "/deps/other/lib/answer.so",
        "/app/program/app/..",
    ] {
        assert!(view.read(&retained, hidden, 0, 64).is_err());
    }
}

#[test]
fn owned_package_clone_shares_immutable_byte_allocations() {
    let original = OwnedPackage {
        record: alloc::rc::Rc::new(vec![1, 2, 3]),
        objects: alloc::rc::Rc::new(vec![vec![4, 5], vec![6]]),
        provenance: alloc::rc::Rc::new(vec![7, 8]),
    };
    let shared = original.clone();
    assert!(alloc::rc::Rc::ptr_eq(&original.record, &shared.record));
    assert!(alloc::rc::Rc::ptr_eq(&original.objects, &shared.objects));
    assert!(alloc::rc::Rc::ptr_eq(
        &original.provenance,
        &shared.provenance
    ));
    assert_eq!(shared.record(), &[1, 2, 3]);
    assert_eq!(shared.objects(), &[vec![4, 5], vec![6]]);
    assert_eq!(shared.provenance(), &[7, 8]);
}
