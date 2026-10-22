//! Synthetic authenticated RawStore facts; no Package retention or guest claim follows.
extern crate std;
use super::*;
use shared::raw_store_service::{
    RawStoreCommitDisposition, RawStoreProviderStatus as Status, RawStoreRefObservation,
};
use std::{collections::BTreeMap, vec, vec::Vec};

const STORE: [u8; 32] = [0x55; 32];
#[repr(align(4096))]
struct Page([u8; RAW_STORE_PAGE_BYTES]);
fn buffer() -> RawHandle {
    RawHandle::new(30, 1, shared::kernel_abi::HandleType::Buffer).unwrap()
}
fn bytes(words: [u64; 4]) -> [u8; 32] {
    let mut output = [0; 32];
    for (to, word) in output.chunks_exact_mut(8).zip(words) {
        to.copy_from_slice(&word.to_le_bytes());
    }
    output
}
pub(crate) fn candidate() -> (BootNativeSourceSelection, CollectedAssembly) {
    use package_native_core::native_deployment_bindings::WorkspaceSelectionProjection;
    let original = packaging::boot_native_source::qemu_system_source_fixture().unwrap();
    let source = original.bytes().to_vec();
    let projection = WorkspaceSelectionProjection::parse(&source).unwrap();
    let mut rows: Vec<_> = (0..projection.forest().node_count())
        .map(|i| {
            let revision = projection.forest().node(i).unwrap().revision();
            shared::package_catalog_service::NodePublication {
                revision,
                winner_record_id: revision,
                ref_sequence: 19,
            }
        })
        .collect();
    rows.sort_by_key(|r| r.revision);
    rows.dedup_by_key(|r| r.revision);
    let mut record = vec![0; assembly::MAX_BYTES];
    let n = assembly::encode(
        assembly::RecordInput {
            store_id: STORE,
            workspace: original.selection().workspace(),
            source_object_id: original.selection().action().source_object_id,
            source_bytes: source.len() as u64,
            publications: &rows,
        },
        &mut record,
    )
    .unwrap();
    record.truncate(n);
    (
        original.selection(),
        CollectedAssembly::synthetic(record, source),
    )
}

struct Model {
    anchor: u64,
    refs: BTreeMap<[u8; 32], ([u8; 32], u64)>,
    objects: BTreeMap<[u8; 32], Vec<u8>>,
    put: Option<(u64, [u8; 32], usize, Vec<u8>)>,
    mutations: usize,
    lose_after: Option<usize>,
    refuse_head: bool,
    requests: Vec<Request>,
}
impl Model {
    fn new() -> Self {
        Self {
            anchor: 2000,
            refs: BTreeMap::new(),
            objects: BTreeMap::new(),
            put: None,
            mutations: 0,
            lose_after: None,
            refuse_head: false,
            requests: Vec::new(),
        }
    }
    fn session(&self) -> RawStoreSessionObservation {
        use shared::raw_store::*;
        RawStoreSessionObservation::new(
            RawStoreSessionState::RecoveredOpen,
            4096,
            STORE,
            RAW_STORE_MINIMUM_CAPACITY_BYTES + RAW_STORE_SEGMENT_BYTES,
            RAW_STORE_MINIMUM_CAPACITY_BYTES,
            RAW_STORE_PAGE_BYTES as u64,
            self.anchor,
            2,
            1,
            1,
            [1; 32],
            [2; 32],
            [3; 32],
            [4; 32],
            1,
            1,
            0,
        )
        .unwrap()
    }
    fn journal(&self) -> RecordInput {
        let id = self.refs[&journal::journal_head_key()].0;
        JournalRecord::parse(&self.objects[&id]).unwrap().input()
    }
    unsafe fn call(
        &mut self,
        request: Request,
        page: *mut u8,
    ) -> Result<RawStoreServiceReply, ReadError> {
        self.requests.push(request);
        let mut changed = false;
        let reply = match request {
            Request::DescribeSession { .. } => {
                let body = self.session().to_le_bytes();
                unsafe {
                    core::ptr::copy_nonoverlapping(body.as_ptr(), page, body.len());
                }
                RawStoreServiceReply::describe_session(self.anchor).unwrap()
            }
            Request::ReadRef { ref_key, .. } => {
                if let Some(&(id, sequence)) = self.refs.get(&bytes(ref_key)) {
                    let body = RawStoreRefObservation::new(id, sequence)
                        .unwrap()
                        .to_le_bytes();
                    unsafe {
                        core::ptr::copy_nonoverlapping(body.as_ptr(), page, body.len());
                    }
                    RawStoreServiceReply::read_ref(sequence).unwrap()
                } else {
                    RawStoreServiceReply::failure(request.operation(), Status::NotFound).unwrap()
                }
            }
            Request::ReadObjectRange {
                object_id,
                object_offset,
                requested_bytes,
                ..
            } => {
                if let Some(body) = self.objects.get(&bytes(object_id)) {
                    let offset = object_offset as usize;
                    let count = core::cmp::min(requested_bytes as usize, body.len() - offset);
                    unsafe {
                        core::ptr::copy_nonoverlapping(body[offset..].as_ptr(), page, count);
                    }
                    RawStoreServiceReply::read_object_range(body.len() as u64, count as u64)
                        .unwrap()
                } else {
                    RawStoreServiceReply::failure(request.operation(), Status::NotFound).unwrap()
                }
            }
            Request::BeginObjectPut {
                operation_id,
                expected_object_id,
                total_bytes,
            } => {
                assert_eq!(operation_id, self.anchor + 1);
                assert!(self.put.is_none());
                self.put = Some((
                    operation_id,
                    bytes(expected_object_id),
                    total_bytes as usize,
                    Vec::new(),
                ));
                RawStoreServiceReply::object_put_progress(request.operation(), 0, total_bytes)
                    .unwrap()
            }
            Request::WriteObjectChunk {
                operation_id,
                object_offset,
                chunk_bytes,
                ..
            } => {
                let (op, _, length, body) = self.put.as_mut().unwrap();
                assert_eq!(*op, operation_id);
                assert_eq!(object_offset as usize, body.len());
                body.extend_from_slice(unsafe {
                    core::slice::from_raw_parts(page, chunk_bytes as usize)
                });
                RawStoreServiceReply::object_put_progress(
                    request.operation(),
                    body.len() as u64,
                    *length as u64,
                )
                .unwrap()
            }
            Request::CommitObjectPut { operation_id } => {
                let (op, id, length, body) = self.put.take().unwrap();
                assert_eq!(op, operation_id);
                assert_eq!(length, body.len());
                assert_eq!(shared::raw_store::raw_store_object_id(&body), id);
                let existed = self.objects.insert(id, body).is_some();
                self.anchor += 1;
                changed = true;
                RawStoreServiceReply::object_put_committed(
                    self.anchor,
                    if existed {
                        RawStoreCommitDisposition::Deduplicated
                    } else {
                        RawStoreCommitDisposition::New
                    },
                )
                .unwrap()
            }
            Request::CompareExchangeRef {
                operation_id,
                ref_key,
                expected_object_id,
                expected_ref_sequence,
                desired_object_id,
            } => {
                let key = bytes(ref_key);
                let id = bytes(desired_object_id);
                assert_eq!(operation_id, self.anchor + 1);
                assert_eq!(
                    self.refs.get(&key).copied().unwrap_or(([0; 32], 0)),
                    (bytes(expected_object_id), expected_ref_sequence)
                );
                assert!(self.objects.contains_key(&id));
                if key == assembly::head_key() && self.refuse_head {
                    self.refuse_head = false;
                    return Err(ReadError::Kernel(KernelCallError::NonCanonicalSuccess));
                }
                if key == journal::journal_head_key() {
                    let op = JournalRecord::parse(&self.objects[&id]).unwrap().input();
                    let journal_ref = self.refs[&retention_key(JOURNAL, id)];
                    if op.kind == journal::Kind::Assembly {
                        let candidate =
                            NativeAssemblyRecord::parse(&self.objects[&op.candidate_record])
                                .unwrap();
                        let candidate_ref = self.refs[&retention_key(RECORD, op.candidate_record)];
                        let source_ref =
                            self.refs[&retention_key(SOURCE, candidate.source_object_id())];
                        assert!(source_ref.1 < candidate_ref.1 && candidate_ref.1 < journal_ref.1);
                        if op.phase == Phase::Prepare {
                            assert_eq!(self.refs.get(&assembly::head_key()).copied(), op.base);
                        } else {
                            assert_eq!(
                                self.refs[&assembly::head_key()],
                                (op.candidate_record, op.committed_head_sequence)
                            );
                        }
                    } else {
                        let selected = shared::blueprint_selection::SelectionRecord::parse(
                            &self.objects[&op.candidate_record],
                        )
                        .unwrap();
                        let selection_ref =
                            self.refs[&retention_key(SELECTION, op.candidate_record)];
                        let configuration_ref = self.refs
                            [&retention_key(CONFIGURATION, selected.next_configuration_object_id)];
                        assert!(
                            configuration_ref.1 < selection_ref.1
                                && selection_ref.1 < journal_ref.1
                        );
                        assert_eq!(self.refs.get(&assembly::head_key()).copied(), op.base);
                    }
                }
                self.anchor += 1;
                self.refs.insert(key, (id, self.anchor));
                changed = true;
                RawStoreServiceReply::ref_compared_exchange(self.anchor, self.anchor).unwrap()
            }
            other => panic!("unexpected original request {other:?}"),
        };
        assert!(reply.is_valid_for(request));
        if changed {
            self.mutations += 1;
            if self.lose_after == Some(self.mutations) {
                self.lose_after = None;
                return Err(ReadError::Kernel(KernelCallError::NonCanonicalSuccess));
            }
        }
        Ok(reply)
    }
    fn run(
        &mut self,
        candidate: &CollectedAssembly,
        limit: usize,
    ) -> Result<PersistedAssembly, Error> {
        let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
        let owner = page.0.as_mut_ptr();
        let mut scratch = vec![0; shared::package_record::MAX_BYTES];
        unsafe {
            persist_inner(
                STORE,
                1,
                candidate,
                buffer(),
                owner,
                &mut scratch,
                limit,
                &mut |request| self.call(request, owner),
            )
        }
    }

    fn run_initial_selection(
        &mut self,
        locator: InitialBlueprintSelectionObjectId,
        committed: PersistedAssembly,
        limit: usize,
        check: impl FnMut(ConfigurationRecord<'_>) -> bool,
    ) -> Result<PersistedSelection, Error> {
        let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
        let owner = page.0.as_mut_ptr();
        let mut scratch = vec![0; shared::package_record::MAX_BYTES];
        unsafe {
            persist_initial_selection_inner(
                STORE,
                1,
                locator,
                committed,
                buffer(),
                owner,
                &mut scratch,
                limit,
                check,
                &mut |request| self.call(request, owner),
            )
        }
    }

    fn run_last_usable(
        &mut self,
        current_selection: [u8; 32],
        committed: PersistedAssembly,
        limit: usize,
        check: impl FnMut(ConfigurationRecord<'_>) -> bool,
    ) -> Result<[u8; 32], Error> {
        let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
        let owner = page.0.as_mut_ptr();
        let mut scratch = vec![0; shared::package_record::MAX_BYTES];
        unsafe {
            persist_last_usable_inner(
                STORE, 1, current_selection, committed, buffer(), owner, &mut scratch,
                limit, check, &mut |request| self.call(request, owner),
            )
        }
    }
}

fn preseed_selection(
    store: &mut Model,
    selected: BootNativeSourceSelection,
    candidate: &CollectedAssembly,
) -> InitialBlueprintSelectionObjectId {
    preseed_selection_with_last(store, selected, candidate, false).0
}

fn preseed_selection_with_last(
    store: &mut Model,
    selected: BootNativeSourceSelection,
    candidate: &CollectedAssembly,
    with_last: bool,
) -> (InitialBlueprintSelectionObjectId, Option<[u8; 32]>) {
    let assembly_id = NativeAssemblyRecord::parse(candidate.record())
        .unwrap()
        .raw_object_id();
    let target = shared::native_action::NativeTargetReference {
        assembly_object_id: assembly_id,
        action: selected.action(),
    };
    let mut dependencies = [assembly_id, selected.action().source_object_id];
    dependencies.sort();
    let mut configuration = vec![0; 4096];
    let length = shared::blueprint_selection::encode_configuration(
        1,
        1,
        target,
        &dependencies,
        &[],
        &mut configuration,
    )
    .unwrap();
    configuration.truncate(length);
    let last_id = if with_last {
        let id = shared::raw_store::raw_store_object_id(&configuration);
        store.objects.insert(id, configuration.clone());
        configuration[24..32].copy_from_slice(&2u64.to_le_bytes());
        Some(id)
    } else {
        None
    };
    let configuration_id = shared::raw_store::raw_store_object_id(&configuration);
    let selection = shared::blueprint_selection::SelectionRecord {
        store_id: STORE,
        workspace_id: 1,
        next_configuration_object_id: configuration_id,
        last_usable_object_id: last_id,
    };
    let mut bytes = [0; shared::blueprint_selection::SELECTION_BYTES];
    selection.encode_into(&mut bytes).unwrap();
    let id = shared::raw_store::raw_store_object_id(&bytes);
    store.objects.insert(configuration_id, configuration);
    store.objects.insert(id, bytes.to_vec());
    store.anchor += if with_last { 3 } else { 2 };
    (InitialBlueprintSelectionObjectId::new(id).unwrap(), last_id)
}

/// Replay the concrete original typed requests through the production invocation wrapper.
pub(crate) fn publication_script() -> (
    BootNativeSourceSelection,
    CollectedAssembly,
    Vec<(Request, RawStoreServiceReply, Vec<u8>)>,
    PersistedAssembly,
) {
    let (selection, candidate) = candidate();
    let mut store = Model::new();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut scratch = vec![0; shared::package_record::MAX_BYTES];
    let mut responses = Vec::new();
    let published = unsafe {
        persist_inner(
            STORE,
            selection.workspace(),
            &candidate,
            buffer(),
            owner,
            &mut scratch,
            32,
            &mut |request| {
                let reply = store.call(request, owner)?;
                let count = match request {
                    Request::WriteObjectChunk { chunk_bytes, .. } => chunk_bytes as usize,
                    Request::DescribeSession { .. }
                    | Request::ReadRef { .. }
                    | Request::ReadObjectRange { .. }
                        if reply.status() == Status::Success =>
                    {
                        reply.inline_words()[1] as usize
                    }
                    _ => 0,
                };
                let body = core::slice::from_raw_parts(owner, count).to_vec();
                responses.push((request, reply, body));
                Ok(reply)
            },
        )
        .unwrap()
    };
    assert_eq!(store.journal().phase, Phase::Committed);
    (selection, candidate, responses, published)
}

#[test]
fn publishes_retained_closure_before_prepare_and_exact_head_then_terminal() {
    let (_, candidate) = candidate();
    let mut store = Model::new();
    let published = store.run(&candidate, 32).unwrap();
    assert_eq!(
        store.refs[&assembly::head_key()],
        (published.object_id, published.ref_sequence)
    );
    let terminal = store.journal();
    assert_eq!((terminal.phase, terminal.sequence), (Phase::Committed, 2));
    assert_eq!(terminal.committed_head_sequence, published.ref_sequence);
    assert!(published.ref_sequence < store.refs[&journal::journal_head_key()].1);
    let before = store.mutations;
    assert_eq!(store.run(&candidate, 32).unwrap(), published);
    assert_eq!(store.mutations, before); // NoChange still re-reads every original claim/Ref/source.
}

#[test]
fn initial_selection_commits_on_journal_without_changing_assembly_head() {
    let (selected, candidate) = candidate();
    let mut store = Model::new();
    let locator = preseed_selection(&mut store, selected, &candidate);
    let assembly = store.run(&candidate, 32).unwrap();
    let before = store.mutations;
    assert_eq!(
        store.run_initial_selection(locator, assembly, 32, |_| false),
        Err(Error::Blueprint(assembler_blueprint::Error::Input))
    );
    assert_eq!(store.mutations, before);
    let published = store
        .run_initial_selection(locator, assembly, 32, |_| true)
        .unwrap();
    assert_eq!(published.object_id, locator.bytes());
    let selection = shared::blueprint_selection::SelectionRecord::parse(
        &store.objects[&locator.bytes()],
    ).unwrap();
    let configuration = shared::blueprint_selection::ConfigurationRecord::parse(
        &store.objects[&selection.next_configuration_object_id],
    ).unwrap();
    assert_eq!(published.configuration_object_id, selection.next_configuration_object_id);
    assert_eq!(published.configuration_bytes, configuration.as_bytes().len());
    assert_eq!(published.payload_offset, configuration.payload_offset());
    assert_eq!(published.configuration_revision, configuration.configuration_revision());
    assert_eq!(published.payload_digest, shared::package_manifest::object_hash(configuration.payload()));
    assert_eq!(published.payload, configuration.payload());
    assert_eq!(
        store.refs[&assembly::head_key()],
        (assembly.object_id, assembly.ref_sequence)
    );
    assert_eq!(store.journal().kind, journal::Kind::Selection);
    assert_eq!(
        (store.journal().phase, store.journal().sequence),
        (Phase::Committed, 4)
    );
    assert_eq!(
        store.journal().base,
        Some((assembly.object_id, assembly.ref_sequence))
    );
    assert!(store.mutations > before);
    let nochange = store.mutations;
    assert_eq!(
        store.run_initial_selection(locator, assembly, 32, |_| true),
        Ok(published)
    );
    assert_eq!(store.mutations, nochange);
}

#[test]
fn last_usable_configuration_is_retained_before_selection_and_checked_on_reboot() {
    let (selected, candidate) = candidate();
    let mut store = Model::new();
    let (locator, last) = preseed_selection_with_last(&mut store, selected, &candidate, true);
    let last = last.unwrap();
    let assembly = store.run(&candidate, 32).unwrap();
    store.run_initial_selection(locator, assembly, 32, |_| true).unwrap();
    let selected_ref = store.refs[&retention_key(SELECTION, locator.bytes())].1;
    assert!(store.refs[&retention_key(CONFIGURATION, last)].1 < selected_ref);
    store.refs.remove(&retention_key(CONFIGURATION, last));
    let before = store.mutations;
    assert!(store.run(&candidate, 32).is_err());
    assert_eq!(store.mutations, before);
}

#[test]
fn last_usable_update_commits_exact_selected_configuration_without_replacing_next() {
    let (selected, candidate) = candidate();
    let mut store = Model::new();
    let locator = preseed_selection(&mut store, selected, &candidate);
    let assembly = store.run(&candidate, 32).unwrap();
    store.run_initial_selection(locator, assembly, 32, |_| true).unwrap();
    let prior = SelectionRecord::parse(&store.objects[&locator.bytes()]).unwrap();
    let before = store.mutations;
    assert_eq!(store.run_last_usable(locator.bytes(), assembly, 32, |_| false), Err(Error::Input));
    assert_eq!(store.mutations, before);
    let updated_id = store.run_last_usable(locator.bytes(), assembly, 32, |_| true).unwrap();
    let updated = SelectionRecord::parse(&store.objects[&updated_id]).unwrap();
    assert_eq!(updated.next_configuration_object_id, prior.next_configuration_object_id);
    assert_eq!(updated.last_usable_object_id, Some(prior.next_configuration_object_id));
    assert_eq!(store.refs[&assembly::head_key()], (assembly.object_id, assembly.ref_sequence));
    assert_eq!((store.journal().kind, store.journal().phase), (Kind::Selection, Phase::Committed));
    assert_eq!(store.journal().candidate_record, updated_id);
    let nochange = store.mutations;
    assert_eq!(store.run_last_usable(locator.bytes(), assembly, 32, |_| true), Ok(updated_id));
    assert_eq!(store.mutations, nochange);
    assert_eq!(store.run_last_usable(locator.bytes(), assembly, 32, |_| false), Err(Error::Input));
    assert_eq!(store.mutations, nochange);
    let recovered = store.run_initial_selection(locator, assembly, 32, |_| true).unwrap();
    assert_eq!(recovered.object_id, updated_id);
    assert_eq!(recovered.configuration_object_id, prior.next_configuration_object_id);
    assert_eq!(store.mutations, nochange);
}

#[test]
fn last_usable_update_rejects_stale_selection_and_missing_retention() {
    let (selected, candidate) = candidate();
    let mut store = Model::new();
    let locator = preseed_selection(&mut store, selected, &candidate);
    let assembly = store.run(&candidate, 32).unwrap();
    store.run_initial_selection(locator, assembly, 32, |_| true).unwrap();
    store.refs.remove(&retention_key(CONFIGURATION,
        SelectionRecord::parse(&store.objects[&locator.bytes()]).unwrap().next_configuration_object_id));
    let before = store.mutations;
    assert!(store.run_last_usable(locator.bytes(), assembly, 32, |_| true).is_err());
    assert_eq!(store.mutations, before);
}

#[test]
fn last_usable_update_rejects_superseded_selection() {
    let (selected, candidate) = candidate();
    let mut store = Model::new();
    let old = preseed_selection(&mut store, selected, &candidate);
    let assembly = store.run(&candidate, 32).unwrap();
    store.run_initial_selection(old, assembly, 32, |_| true).unwrap();
    let newer = preseed_selection_with_last(&mut store, selected, &candidate, true).0;
    store.run_initial_selection(newer, assembly, 32, |_| true).unwrap();
    let before = store.mutations;
    assert_eq!(store.run_last_usable(old.bytes(), assembly, 32, |_| true), Err(Error::HeadChanged));
    assert_eq!(store.mutations, before);
}

#[test]
fn reboot_uses_latest_committed_next_start_after_signed_seed() {
    let (selected, candidate) = candidate();
    let mut store = Model::new();
    let seed = preseed_selection(&mut store, selected, &candidate);
    let assembly = store.run(&candidate, 32).unwrap();
    store.run_initial_selection(seed, assembly, 32, |_| true).unwrap();
    let newer = preseed_selection_with_last(&mut store, selected, &candidate, true).0;
    let current = store.run_initial_selection(newer, assembly, 32, |_| true).unwrap();
    let before = store.mutations;
    let recovered = store.run_initial_selection(seed, assembly, 32, |_| true).unwrap();
    assert_eq!(recovered.object_id, current.object_id);
    assert_eq!(recovered.configuration_object_id, current.configuration_object_id);
    assert_eq!(store.mutations, before);
}

#[test]
fn every_durable_last_usable_reply_loss_resumes_same_selection() {
    let (selected, candidate) = candidate();
    let mut baseline = Model::new();
    let baseline_old = preseed_selection(&mut baseline, selected, &candidate);
    let baseline_assembly = baseline.run(&candidate, 32).unwrap();
    baseline.run_initial_selection(baseline_old, baseline_assembly, 32, |_| true).unwrap();
    let before = baseline.mutations;
    baseline.run_last_usable(baseline_old.bytes(), baseline_assembly, 32, |_| true).unwrap();
    let durable_boundaries = baseline.mutations - before;
    for boundary in 1..=durable_boundaries {
        let mut store = Model::new();
        let old = preseed_selection(&mut store, selected, &candidate);
        let assembly = store.run(&candidate, 32).unwrap();
        store.run_initial_selection(old, assembly, 32, |_| true).unwrap();
        store.lose_after = Some(store.mutations + boundary);
        assert!(matches!(store.run_last_usable(old.bytes(), assembly, 32, |_| true),
            Err(Error::Raw(ReadError::Kernel(_)))), "boundary {boundary}");
        let observed = store.journal();
        if observed.phase == Phase::Prepare {
            let before_reboot = store.mutations;
            let recovered = store.run_initial_selection(old, assembly, 32, |_| true).unwrap();
            assert_eq!(recovered.object_id, old.bytes());
            assert_eq!(store.mutations, before_reboot);
        }
        let updated = store.run_last_usable(old.bytes(), assembly, 32, |_| true).unwrap();
        let terminal = store.journal();
        assert_eq!((terminal.kind, terminal.phase, terminal.candidate_record),
            (Kind::Selection, Phase::Committed, updated));
        if observed.phase == Phase::Prepare {
            assert_eq!(terminal.operation_token, observed.operation_token);
        }
        assert_eq!(store.refs[&assembly::head_key()], (assembly.object_id, assembly.ref_sequence));
    }
}

#[test]
fn every_durable_selection_reply_loss_resumes_original_prepare() {
    let (selected, candidate) = candidate();
    for boundary in 1..=10 {
        let mut store = Model::new();
        let locator = preseed_selection(&mut store, selected, &candidate);
        let assembly = store.run(&candidate, 32).unwrap();
        store.lose_after = Some(store.mutations + boundary);
        assert!(
            matches!(
                store.run_initial_selection(locator, assembly, 32, |_| true),
                Err(Error::Raw(ReadError::Kernel(_)))
            ),
            "boundary {boundary}"
        );
        let observed = store.journal();
        let before_recovery = store.mutations;
        assert_eq!(store.run(&candidate, 32), Ok(assembly), "boundary {boundary}");
        assert_eq!(store.mutations, before_recovery);
        let result = store
            .run_initial_selection(locator, assembly, 32, |_| true)
            .unwrap();
        assert_eq!(result.object_id, locator.bytes());
        let terminal = store.journal();
        assert_eq!(
            (terminal.kind, terminal.phase, terminal.sequence),
            (journal::Kind::Selection, Phase::Committed, 4)
        );
        assert_eq!(
            store.refs[&assembly::head_key()],
            (assembly.object_id, assembly.ref_sequence)
        );
        if observed.kind == journal::Kind::Selection {
            assert_eq!(terminal.operation_token, observed.operation_token);
            assert_eq!(terminal.candidate_record, observed.candidate_record);
        }
    }
}

#[test]
fn every_durable_reply_loss_resumes_the_same_original_operation() {
    let (_, candidate) = candidate();
    for boundary in 1..=11 {
        let mut store = Model::new();
        store.lose_after = Some(boundary);
        assert!(
            matches!(
                store.run(&candidate, 32),
                Err(Error::Raw(ReadError::Kernel(_)))
            ),
            "boundary {boundary}"
        );
        let original = store
            .refs
            .get(&journal::journal_head_key())
            .map(|_| store.journal());
        let requests_after_failure = store.requests.len();
        let published = store.run(&candidate, 32).unwrap();
        let terminal = store.journal();
        assert_eq!((terminal.phase, terminal.sequence), (Phase::Committed, 2));
        if let Some(original) = original {
            assert_eq!(terminal.operation_token, original.operation_token);
            assert_eq!(terminal.base, original.base);
            assert_eq!(terminal.candidate_record, original.candidate_record);
        }
        assert_eq!(terminal.committed_head_sequence, published.ref_sequence);
        if boundary >= 8 {
            assert!(!store.requests[requests_after_failure..].iter().any(|r| matches!(r,
                Request::CompareExchangeRef { ref_key, .. } if bytes(*ref_key)==assembly::head_key())));
        }
    }
}

#[test]
fn unchanged_base_pending_continues_and_different_candidate_does_not_cancel_it() {
    let (_, candidate) = candidate();
    let mut store = Model::new();
    store.refuse_head = true;
    assert!(store.run(&candidate, 32).is_err());
    let pending = store.journal();
    assert_eq!(pending.phase, Phase::Prepare);
    assert!(!store.refs.contains_key(&assembly::head_key()));
    let mut altered = candidate.record().to_vec();
    altered[assembly::HEADER_BYTES + 32] ^= 1;
    let other = CollectedAssembly::synthetic(altered, candidate.source().to_vec());
    let before = store.mutations;
    assert_eq!(store.run(&other, 32), Err(Error::HeadChanged));
    assert_eq!(store.mutations, before);
    store.run(&candidate, 32).unwrap();
    assert_eq!(store.journal().operation_token, pending.operation_token);
    assert_eq!(store.journal().phase, Phase::Committed);
}

#[test]
fn missing_historical_refs_claims_or_corrupt_source_fail_without_repair_or_nochange() {
    for damage in 0..6 {
        let (_, candidate) = candidate();
        let mut store = Model::new();
        let head = store.run(&candidate, 32).unwrap();
        let record = NativeAssemblyRecord::parse(candidate.record()).unwrap();
        match damage {
            0 => {
                store.refs.remove(&journal::journal_head_key());
            }
            1 => {
                let id = store.refs[&journal::journal_head_key()].0;
                store.refs.remove(&retention_key(JOURNAL, id));
            }
            2 => {
                store.refs.remove(&retention_key(RECORD, head.object_id));
            }
            3 => {
                store
                    .refs
                    .remove(&retention_key(SOURCE, record.source_object_id()));
            }
            4 => {
                store.objects.remove(&head.object_id);
            }
            5 => {
                store.objects.get_mut(&record.source_object_id()).unwrap()[8] ^= 1;
            }
            _ => unreachable!(),
        }
        let before = store.mutations;
        assert!(store.run(&candidate, 32).is_err(), "damage {damage}");
        assert_eq!(store.mutations, before);
    }
}

fn committed_selection_history(
    selected: BootNativeSourceSelection,
    candidate: &CollectedAssembly,
) -> (Model, [u8; 32], [u8; 32], PersistedAssembly) {
    let mut store = Model::new();
    let published = store.run(&candidate, 32).unwrap();
    let previous = store.refs[&journal::journal_head_key()].0;
    let target = shared::native_action::NativeTargetReference {
        assembly_object_id: published.object_id,
        action: selected.action(),
    };
    let mut dependencies = [published.object_id, selected.action().source_object_id];
    dependencies.sort();
    let mut configuration = vec![0; 4096];
    let length = shared::blueprint_selection::encode_configuration(
        1,
        1,
        target,
        &dependencies,
        &[],
        &mut configuration,
    )
    .unwrap();
    configuration.truncate(length);
    let configuration_id = shared::raw_store::raw_store_object_id(&configuration);
    let selection_record = shared::blueprint_selection::SelectionRecord {
        store_id: STORE,
        workspace_id: 1,
        next_configuration_object_id: configuration_id,
        last_usable_object_id: None,
    };
    let mut selection_bytes = [0; shared::blueprint_selection::SELECTION_BYTES];
    selection_record.encode_into(&mut selection_bytes).unwrap();
    let selection_id = shared::raw_store::raw_store_object_id(&selection_bytes);
    let selection = RecordInput {
        kind: journal::Kind::Selection,
        phase: Phase::Prepare,
        sequence: 3,
        previous,
        store_id: STORE,
        workspace: 1,
        operation_token: [0x71; 32],
        base: Some((published.object_id, published.ref_sequence)),
        candidate_record: selection_id,
        candidate_bytes: shared::blueprint_selection::SELECTION_BYTES as u64,
        committed_head_sequence: 0,
    };
    let mut prepare = [0; journal::BYTES];
    journal::encode(selection, &mut prepare).unwrap();
    let prepare_id = shared::raw_store::raw_store_object_id(&prepare);
    let mut committed = selection;
    committed.phase = Phase::Committed;
    committed.sequence = 4;
    committed.previous = prepare_id;
    let mut terminal = [0; journal::BYTES];
    journal::encode(committed, &mut terminal).unwrap();
    let terminal_id = shared::raw_store::raw_store_object_id(&terminal);
    store.objects.insert(configuration_id, configuration);
    store.objects.insert(selection_id, selection_bytes.to_vec());
    store.objects.insert(prepare_id, prepare.to_vec());
    store.objects.insert(terminal_id, terminal.to_vec());
    store.anchor += 1;
    store.refs.insert(
        retention_key(CONFIGURATION, configuration_id),
        (configuration_id, store.anchor),
    );
    store.anchor += 1;
    store.refs.insert(
        retention_key(SELECTION, selection_id),
        (selection_id, store.anchor),
    );
    store.anchor += 1;
    store.refs.insert(
        retention_key(JOURNAL, prepare_id),
        (prepare_id, store.anchor),
    );
    store.anchor += 1;
    store.refs.insert(
        retention_key(JOURNAL, terminal_id),
        (terminal_id, store.anchor),
    );
    store.anchor += 1;
    store
        .refs
        .insert(journal::journal_head_key(), (terminal_id, store.anchor));
    (store, configuration_id, selection_id, published)
}

#[test]
fn committed_selection_history_preserves_assembly_nochange_and_next_write() {
    let (selected, candidate) = candidate();
    let (mut store, _, _, published) = committed_selection_history(selected, &candidate);
    let before = store.mutations;
    assert_eq!(store.run(&candidate, 32), Ok(published));
    assert_eq!(store.mutations, before);
    let mut changed = candidate.record().to_vec();
    changed[assembly::HEADER_BYTES + 32] ^= 2;
    let other = CollectedAssembly::synthetic(changed, candidate.source().to_vec());
    let next = store.run(&other, 32).unwrap();
    assert_ne!(next.object_id, published.object_id);
    assert_eq!(store.journal().sequence, 6);
}

#[test]
fn selection_and_configuration_retention_can_precede_commit_in_either_order() {
    let (selected, candidate) = candidate();
    let (mut store, configuration_id, selection_id, assembly) =
        committed_selection_history(selected, &candidate);
    let configuration_key = retention_key(CONFIGURATION, configuration_id);
    let selection_key = retention_key(SELECTION, selection_id);
    let configuration_sequence = store.refs[&configuration_key].1;
    let selection_sequence = store.refs[&selection_key].1;
    store.refs.get_mut(&configuration_key).unwrap().1 = selection_sequence;
    store.refs.get_mut(&selection_key).unwrap().1 = configuration_sequence;
    assert!(store.refs[&selection_key].1 < store.refs[&configuration_key].1);
    assert_eq!(store.run(&candidate, 32), Ok(assembly));
    assert!(store.run_last_usable(selection_id, assembly, 32, |_| true).is_ok());
}

#[test]
fn missing_or_damaged_historical_selection_claims_stop_before_new_write() {
    for damage in 0..4 {
        let (selected, candidate) = candidate();
        let (mut store, configuration_id, selection_id, _) =
            committed_selection_history(selected, &candidate);
        match damage {
            0 => {
                store.refs.remove(&retention_key(SELECTION, selection_id));
            }
            1 => {
                store
                    .refs
                    .remove(&retention_key(CONFIGURATION, configuration_id));
            }
            2 => store.objects.get_mut(&selection_id).unwrap()[48] ^= 1,
            3 => store.objects.get_mut(&configuration_id).unwrap()[24] ^= 1,
            _ => unreachable!(),
        };
        let before = store.mutations;
        assert!(store.run(&candidate, 32).is_err(), "damage {damage}");
        assert_eq!(store.mutations, before);
    }
}

#[test]
fn completed_history_allows_a_new_selection_with_exact_nonempty_base() {
    let (_, candidate) = candidate();
    let mut store = Model::new();
    let original = store.run(&candidate, 32).unwrap();
    let previous = store.refs[&journal::journal_head_key()];
    let old = store.journal();
    let mut changed = candidate.record().to_vec();
    changed[assembly::HEADER_BYTES + 32] ^= 2;
    let desired = CollectedAssembly::synthetic(changed, candidate.source().to_vec());
    // A distinct synthetic package publication is already durable before this candidate.
    let next = store.run(&desired, 32).unwrap();
    assert_ne!(next.object_id, original.object_id);
    let terminal = store.journal();
    assert_eq!(terminal.sequence, 4);
    assert_eq!(
        terminal.base,
        Some((original.object_id, original.ref_sequence))
    );
    assert_ne!(terminal.operation_token, old.operation_token);
    let prepare = JournalRecord::parse(&store.objects[&terminal.previous])
        .unwrap()
        .input();
    assert_eq!(prepare.previous, previous.0);
    assert_eq!(prepare.base, terminal.base);
    assert_eq!(terminal.committed_head_sequence, next.ref_sequence);
}

#[test]
fn independent_history_budget_rejects_before_new_publication() {
    let (_, candidate) = candidate();
    let mut store = Model::new();
    store.run(&candidate, 32).unwrap();
    let before = store.mutations;
    assert_eq!(store.run(&candidate, 1), Err(Error::Capacity));
    assert_eq!(store.mutations, before);
    let mut changed = candidate.record().to_vec();
    changed[assembly::HEADER_BYTES + 32] ^= 2;
    let other = CollectedAssembly::synthetic(changed, candidate.source().to_vec());
    assert_eq!(store.run(&other, 3), Err(Error::Capacity));
    assert_eq!(store.mutations, before);
    store.run(&other, 4).unwrap();
    let full = store.mutations;
    assert!(store.run(&other, 4).is_ok());
    assert_eq!(store.mutations, full);
    assert_eq!(store.run(&candidate, 4), Err(Error::Capacity));
    assert_eq!(store.mutations, full);
}

#[test]
fn maximum_source_record_and_history_fit_original_allocator_in_two_incarnations() {
    use core::ptr::NonNull;
    use mem::{Heap, Owner, Page, MAX_PAGES, PAGE};
    use std::alloc::{alloc_zeroed, dealloc, Layout};
    let scratch = shared::boot_native_source::MAX_SOURCE_BYTES;
    let count = history_limit(MAX_PAGES, scratch).unwrap();
    assert_eq!(count, 6582); // original 64 * 32-KiB arena, both 256-KiB copies and record page
    let layout = Layout::from_size_align(MAX_PAGES * PAGE, PAGE).unwrap();
    let base = NonNull::new(unsafe { alloc_zeroed(layout) }).unwrap();
    let mut controls: Vec<_> = (0..MAX_PAGES).map(|_| Page::EMPTY).collect();
    for incarnation in 1..=2 {
        let mut heap = unsafe {
            Heap::new(
                base.as_ptr(),
                layout.size(),
                &mut controls,
                Owner {
                    thread: 1,
                    epoch: incarnation,
                },
                incarnation,
            )
        }
        .unwrap();
        let pointers = [
            heap.alloc(scratch).unwrap(),
            heap.alloc(scratch).unwrap(),
            heap.alloc(assembly::MAX_BYTES).unwrap(),
            heap.alloc_layout(Layout::from_size_align(count * journal::BYTES, 1).unwrap())
                .unwrap(),
            heap.alloc_layout(
                Layout::from_size_align(count * core::mem::size_of::<u64>(), 8).unwrap(),
            )
            .unwrap(),
        ];
        assert!(heap.stats().allocated_bytes <= layout.size());
        for pointer in pointers.into_iter().rev() {
            unsafe { heap.dealloc(pointer) }.unwrap();
        }
        assert_eq!(heap.stats().live_blocks, 0);
    }
    // The next Prepare/terminal pair would consume another page: reject it before publishing.
    assert!((count + 2) * journal::BYTES > 45 * PAGE);
    assert!(history_limit(MAX_PAGES + 1, scratch).is_err());
    assert!(history_limit(17, scratch).is_err());
    unsafe {
        dealloc(base.as_ptr(), layout);
    }
}

#[test]
fn actual_retained_pages_leave_only_complete_admissible_history_pairs() {
    use mem::{MAX_PAGES, PAGE};
    for retained in 1..MAX_PAGES {
        match history_limit_after_inputs(MAX_PAGES, retained) {
            Ok(count) => {
                assert_eq!(count % 2, 0);
                let pages = |n: usize| {
                    (n * journal::BYTES).div_ceil(PAGE)
                        + (n * core::mem::size_of::<u64>()).div_ceil(PAGE)
                };
                assert!(pages(count) <= MAX_PAGES - retained);
                assert!(pages(count + 2) > MAX_PAGES - retained);
            }
            Err(Error::Capacity) => assert!(MAX_PAGES - retained < 2),
            other => panic!("unexpected capacity result: {other:?}"),
        }
    }
    for (arena, retained) in [
        (0, 1),
        (MAX_PAGES + 1, 1),
        (MAX_PAGES, 0),
        (MAX_PAGES, MAX_PAGES),
        (MAX_PAGES, MAX_PAGES + 1),
    ] {
        assert_eq!(
            history_limit_after_inputs(arena, retained),
            Err(Error::Capacity)
        );
    }
}
