#[test]
fn proof_published_unreferenced_revision_survives_entry_catalog_verification() {
    let policy = fixture_policy_preimage();
    let a_record = record_bytes(&policy);
    let a_parsed = PackageRecord::parse(&a_record).unwrap();
    let a_revision = a_parsed.manifest().revision_digest();
    let a_root = raw_id(&a_record);
    let a_length = a_record.len() as u64;
    let a_index_ids: Vec<_> = (0..a_parsed.manifest().counts()[0])
        .map(|i| a_parsed.object_mapping(i).unwrap().first_index())
        .collect();
    let a_provenance_index = a_parsed.provenance_mapping().first_index();

    let base = journal::RecordInput {
        phase: journal::Phase::Prepare,
        sequence: 1,
        previous: [0; 32],
        store_id: STORE,
        caller: journal::Caller::BootServiceSet { role: 10 },
        operation_token: [0xA1; 32],
        candidate_record: a_root,
        package_revision: a_revision,
        candidate_bytes: a_length,
        observed_winner: [0; 32],
        observed_winner_sequence: 0,
        publication_sequence: 0,
    };
    let mut prepare = [0; journal::BYTES];
    journal::encode(&base, &mut prepare).unwrap();
    let mut published = base;
    published.phase = journal::Phase::Published;
    published.sequence = 2;
    published.previous = raw_id(&prepare);
    published.publication_sequence = 100;
    let mut published_bytes = [0; journal::BYTES];
    journal::encode(&published, &mut published_bytes).unwrap();
    let prepare_id = raw_id(&prepare);
    let published_id = raw_id(&published_bytes);

    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(owner, vec![
        response(Request::DescribeSession { buffer_offset: 0, buffer: BUFFER }, Status::Success,
            [2000, RAW_STORE_SESSION_OBSERVATION_BYTES as u64], session().to_le_bytes().to_vec()),
        ref_response(journal::journal_head_key(), published_id, 1000),
        response(Request::ReadObjectRange { object_id: words(published_id), object_offset: 0,
            requested_bytes: journal::BYTES as u64, buffer_offset: 0, buffer: BUFFER },
            Status::Success, [journal::BYTES as u64; 2], published_bytes.to_vec()),
        response(Request::ReadObjectRange { object_id: words(prepare_id), object_offset: 0,
            requested_bytes: journal::BYTES as u64, buffer_offset: 0, buffer: BUFFER },
            Status::Success, [journal::BYTES as u64; 2], prepare.to_vec()),
        ref_response(journal::revision_ref_key(a_revision), a_root, 100),
    ]);
    let mut history = RecoveredJournal::new();
    let recovered = recover(&mut history, owner, &mut fake).unwrap();
    assert_eq!(recovered, session());
    assert!(fake.responses.is_empty());
    let a_publication = history.publication(a_revision).unwrap().unwrap();
    assert_eq!(a_publication.phase, journal::Phase::Published);
    assert_eq!(a_publication.candidate_record, a_root);
    assert_eq!(a_publication.candidate_bytes, a_length);

    // The entry's machine catalog selects B. B has a real Native record and complete valid closure.
    let (b_record, b_storage) = native_record(&policy, 1);
    let b_parsed = PackageRecord::parse(&b_record).unwrap();
    let b_revision = b_parsed.manifest().revision_digest();
    let b_root = raw_id(&b_record);
    assert_ne!(a_revision, b_revision);
    assert_ne!(a_root, b_root);
    let b_catalog = catalog_with_revision(b_revision);
    let parsed_catalog = Catalog::parse(&b_catalog).unwrap();
    assert_eq!(parsed_catalog.forest().node(0).unwrap().revision(), b_revision);
    assert_ne!(parsed_catalog.forest().node(0).unwrap().revision(), a_revision);
    let expected = CatalogBinding::for_catalog(STORE, &parsed_catalog).unwrap();

    fake.responses = vec![
        catalog_chunk(expected, 0, &b_catalog),
        ref_response(journal::revision_ref_key(b_revision), b_root, 101),
    ].into();
    let mut catalog_destination = vec![0xa5; b_catalog.len()];
    let verified = bind_catalog(expected, &mut catalog_destination, owner, &mut fake).unwrap();
    assert_eq!(verified.publications().len(), 1);
    assert_eq!(verified.publications()[0].revision, b_revision);
    assert_eq!(verified.publications()[0].winner_record_id, b_root);
    assert!(fake.responses.is_empty());

    // Queue only B's record, indexes, fragments and provenance. Any query of A's dummy root or
    // child IDs has no matching scripted reply and makes Fake::run fail the test.
    let mut b_reads = object_chunks(b_root, &b_record);
    b_reads.extend(record_mapping_responses(&b_parsed, &b_storage));
    let expected_reply_count = b_reads.len();
    fake.responses = b_reads.into();
    let mut record_destination = vec![0xa5; package_record::MAX_BYTES];
    let mut scratch = vec![0xa5; MAX_READ_BYTES];
    assert_eq!(verify_records(&policy, &verified, &mut record_destination, &mut scratch, owner, &mut fake), Ok(()));
    assert!(fake.responses.is_empty());
    assert_eq!(&record_destination[..b_record.len()], &b_record);

    // A's canonical root, index and provenance descriptors are deliberately absent from the
    // scripted replies; all remained unqueried, while the independent journal fact still exists.
    assert_ne!(a_root, b_root);
    assert!(a_index_ids.iter().all(|id| !b_storage.0.contains_key(id)));
    assert!(!b_storage.0.contains_key(&a_provenance_index));
    assert_eq!(history.publication(a_revision).unwrap().unwrap().candidate_record, a_root);
    assert!(expected_reply_count > 0);
}
