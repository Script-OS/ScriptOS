#![cfg(feature = "raw-store-format")]

use shared::identity_creation as ic;
use shared::identity_user_record as ur;
use shared::kernel_abi::{ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind};

fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}
fn put64(b: &mut [u8], at: usize, v: u64) {
    b[at..at + 8].copy_from_slice(&v.to_le_bytes());
}

fn input(phase: ic::Phase, kind: ic::CreationKind, seq: u64, id: u64) -> ic::RecordInput {
    ic::RecordInput {
        phase,
        kind,
        sequence: seq,
        reserved_user_id: id,
        previous: [0; 32],
        store_id: [0x11; 32],
        user_record: [0x22; 32],
        initial_membership: [0x33; 32],
        credential_id: 0,
        credential_generation: 0,
    }
}

fn encoded(i: &ic::RecordInput) -> Vec<u8> {
    let mut b = vec![0; ic::BYTES];
    ic::encode(i, &mut b).unwrap();
    b
}

fn golden() -> [u8; 176] {
    let mut b = [0; 176];
    b[..8].copy_from_slice(b"SOSICJ01");
    put16(&mut b, 8, 1);
    put16(&mut b, 10, 176);
    b[12] = 1;
    b[13] = 1;
    put64(&mut b, 16, 1);
    put64(&mut b, 24, 1);
    b[64..96].fill(0x11);
    b[96..128].fill(0x22);
    b[128..160].fill(0x33);
    b
}

fn caller(kind: ReceivedSubjectKind) -> ReceivedCallerIdentity {
    match kind {
        ReceivedSubjectKind::User => ReceivedCallerIdentity {
            process_slot: 2,
            process_generation: 3,
            subject_kind: kind,
            issuer_kind: ReceivedIssuerKind::Assembler,
            workspace_generation: 4,
            subject_primary: 7,
            subject_role: 0,
            workspace_id: 5,
            package_instance_id: 6,
            issuer_revision: 8,
        },
        // This helper creates valid schema-one UserRecords; System is explicitly unsupported.
        ReceivedSubjectKind::System => panic!("UserRecord v1 has no System creator fixture"),
        ReceivedSubjectKind::BootRoot => ReceivedCallerIdentity {
            process_slot: 2,
            process_generation: 3,
            subject_kind: kind,
            issuer_kind: ReceivedIssuerKind::BootServiceSet,
            workspace_generation: 4,
            subject_primary: 9,
            subject_role: 10,
            workspace_id: 5,
            package_instance_id: 6,
            issuer_revision: 9,
        },
    }
}

fn user_bytes(id: u64, kind: ReceivedSubjectKind) -> Vec<u8> {
    let i = ur::RecordInput {
        user_id: id,
        identity_revision: 1,
        created_by: caller(kind),
        creation_operation: [0xa5; 32],
        state: ur::UserState::Active,
        login_name: "alice",
        display_name: Some("Alice"),
    };
    let mut b = vec![0; ur::MAX_BYTES];
    let n = ur::encode(&i, &mut b).unwrap();
    b.truncate(n);
    b
}

fn wrong_store(x: &mut ic::RecordInput) {
    x.store_id = [0x99; 32];
}
fn wrong_sequence(x: &mut ic::RecordInput) {
    x.sequence = 7;
}
fn wrong_kind(x: &mut ic::RecordInput) {
    x.kind = ic::CreationKind::Bootstrap;
}
fn wrong_id(x: &mut ic::RecordInput) {
    x.reserved_user_id = 4;
}
fn wrong_user(x: &mut ic::RecordInput) {
    x.user_record = [0x77; 32];
}
fn wrong_membership_prepare(x: &mut ic::RecordInput) {
    x.initial_membership = [0x66; 32];
}
fn wrong_kind_prepare(x: &mut ic::RecordInput) {
    x.kind = ic::CreationKind::Managed;
}

#[test]
fn independent_176_byte_golden_and_wire_bounds() {
    let b = golden();
    let p = ic::CreationRecord::parse(&b).unwrap();
    assert_eq!(
        p.input(),
        input(ic::Phase::Prepare, ic::CreationKind::Bootstrap, 1, 1)
    );
    assert_eq!(p.as_bytes(), &b);
    assert_eq!(encoded(&p.input()), b);

    for n in 0..ic::BYTES {
        assert_eq!(ic::CreationRecord::parse(&b[..n]), Err(ic::Error::Format));
    }
    let mut long = b.to_vec();
    long.push(0);
    assert_eq!(ic::CreationRecord::parse(&long), Err(ic::Error::Format));
    for (at, value) in [(8, 2u16), (10, 175u16), (14, 1u16)] {
        let mut x = b;
        put16(&mut x, at, value);
        assert_eq!(ic::CreationRecord::parse(&x), Err(ic::Error::Format));
    }
    for (at, value) in [(0, 0), (12, 0), (12, 4), (13, 0), (13, 3), (15, 1)] {
        let mut x = b;
        x[at] = value;
        assert_eq!(ic::CreationRecord::parse(&x), Err(ic::Error::Format));
    }
}

#[test]
fn validation_table_covers_reserved_phase_kind_nonzero_parity_and_credentials() {
    let cases: &[(fn(&mut ic::RecordInput), ic::Error)] = &[
        (|x| x.sequence = 0, ic::Error::Format),
        (|x| x.reserved_user_id = 0, ic::Error::Format),
        (|x| x.reserved_user_id = 2, ic::Error::Format),
        (|x| x.store_id = [0; 32], ic::Error::Format),
        (|x| x.user_record = [0; 32], ic::Error::Format),
        (|x| x.sequence = 2, ic::Error::Format),
        (|x| x.previous = [1; 32], ic::Error::Format),
        (|x| x.kind = ic::CreationKind::Managed, ic::Error::Format),
        (|x| x.phase = ic::Phase::Created, ic::Error::Format),
        (|x| x.credential_id = 1, ic::Error::Format),
        (|x| x.credential_generation = 1, ic::Error::Format),
    ];
    for (change, expected) in cases {
        let mut x = input(ic::Phase::Prepare, ic::CreationKind::Bootstrap, 1, 1);
        change(&mut x);
        let mut output = [0xa7; 176];
        assert_eq!(ic::encode(&x, &mut output), Err(*expected));
        assert_eq!(output, [0xa7; 176]);
    }
    let mut c = input(ic::Phase::Created, ic::CreationKind::Bootstrap, 2, 1);
    c.previous = [0x44; 32];
    c.credential_id = 7;
    c.credential_generation = 8;
    assert_eq!(ic::CreationRecord::parse(&encoded(&c)).unwrap().input(), c);
    for (id, generation) in [(0, 0), (0, 1), (1, 0)] {
        let mut bad = c;
        bad.credential_id = id;
        bad.credential_generation = generation;
        assert_eq!(ic::encode(&bad, &mut [0; 176]), Err(ic::Error::Format));
    }
    let mut aborted = c;
    aborted.phase = ic::Phase::Aborted;
    assert_eq!(ic::encode(&aborted, &mut [0; 176]), Err(ic::Error::Format));
    let mut out = [0xa7; ic::BYTES - 1];
    assert_eq!(ic::encode(&c, &mut out), Err(ic::Error::Output));
    assert!(out.iter().all(|&v| v == 0xa7));
}

#[test]
fn raw_object_and_head_domains_are_independent() {
    let b = encoded(&input(
        ic::Phase::Prepare,
        ic::CreationKind::Bootstrap,
        1,
        1,
    ));
    let p = ic::CreationRecord::parse(&b).unwrap();
    let mut h = blake3::Hasher::new();
    h.update(b"ScriptOS RawStore Object v1\0");
    h.update(&b);
    assert_eq!(p.raw_object_id(), *h.finalize().as_bytes());
    assert_eq!(
        ic::head_ref_key(),
        *blake3::hash(b"ScriptOS Identity Journal Head v1\0").as_bytes()
    );
    assert_ne!(p.raw_object_id(), ic::head_ref_key());
}

#[test]
fn successor_chain_and_all_link_rejections() {
    let p1 = encoded(&input(
        ic::Phase::Prepare,
        ic::CreationKind::Bootstrap,
        1,
        1,
    ));
    let r1 = ic::CreationRecord::parse(&p1).unwrap();
    let mut a2i = input(ic::Phase::Aborted, ic::CreationKind::Bootstrap, 2, 1);
    a2i.previous = r1.raw_object_id();
    let a2 = encoded(&a2i);
    let r2 = ic::CreationRecord::parse(&a2).unwrap();
    assert!(ic::check_successor(&r1, &r2).is_ok());
    let mut p3i = input(ic::Phase::Prepare, ic::CreationKind::Bootstrap, 3, 2);
    p3i.previous = r2.raw_object_id();
    let p3 = encoded(&p3i);
    let r3 = ic::CreationRecord::parse(&p3).unwrap();
    assert!(ic::check_successor(&r2, &r3).is_ok());
    let mut c4i = input(ic::Phase::Created, ic::CreationKind::Bootstrap, 4, 2);
    c4i.previous = r3.raw_object_id();
    c4i.credential_id = 9;
    c4i.credential_generation = 1;
    let c4 = encoded(&c4i);
    let r4 = ic::CreationRecord::parse(&c4).unwrap();
    assert!(ic::check_successor(&r3, &r4).is_ok());
    let mut p5i = input(ic::Phase::Prepare, ic::CreationKind::Managed, 5, 3);
    p5i.previous = r4.raw_object_id();
    let p5 = encoded(&p5i);
    let r5 = ic::CreationRecord::parse(&p5).unwrap();
    assert!(ic::check_successor(&r4, &r5).is_ok());

    let mut bad;
    for change in [
        wrong_store as fn(&mut ic::RecordInput),
        wrong_sequence,
        wrong_kind,
        wrong_id,
    ] {
        bad = p5i;
        change(&mut bad);
        bad.previous = r4.raw_object_id();
        let qbytes = encoded(&bad);
        let q = ic::CreationRecord::parse(&qbytes).unwrap();
        assert_eq!(ic::check_successor(&r4, &q), Err(ic::Error::Link));
    }
    let mut wrong_link = p5i;
    wrong_link.previous = [0x98; 32];
    let wrong_link_bytes = encoded(&wrong_link);
    let wrong_link_record = ic::CreationRecord::parse(&wrong_link_bytes).unwrap();
    assert_eq!(
        ic::check_successor(&r4, &wrong_link_record),
        Err(ic::Error::Link)
    );
    for change in [
        wrong_user as fn(&mut ic::RecordInput),
        wrong_membership_prepare,
        wrong_kind_prepare,
    ] {
        let mut qinput = input(ic::Phase::Aborted, ic::CreationKind::Bootstrap, 2, 1);
        qinput.previous = r1.raw_object_id();
        change(&mut qinput);
        let qbytes = encoded(&qinput);
        let q = ic::CreationRecord::parse(&qbytes).unwrap();
        assert_eq!(ic::check_successor(&r1, &q), Err(ic::Error::Link));
    }
    let mut overflow = input(
        ic::Phase::Aborted,
        ic::CreationKind::Bootstrap,
        u64::MAX - 1,
        u64::MAX,
    );
    overflow.previous = r4.raw_object_id();
    let overflow_bytes = encoded(&overflow);
    let overflow_record = ic::CreationRecord::parse(&overflow_bytes).unwrap();
    assert_eq!(
        ic::check_successor(&overflow_record, &r5),
        Err(ic::Error::Link)
    );
}

#[test]
fn check_user_record_requires_exact_id_revision_state_and_subject() {
    let mut i = input(ic::Phase::Created, ic::CreationKind::Bootstrap, 2, 7);
    i.previous = [0x44; 32];
    i.credential_id = 1;
    i.credential_generation = 1;
    let user = user_bytes(7, ReceivedSubjectKind::BootRoot);
    let mut linked = i;
    let mut user_hash = blake3::Hasher::new();
    user_hash.update(b"ScriptOS RawStore Object v1\0");
    user_hash.update(&user);
    linked.user_record = *user_hash.finalize().as_bytes();
    let linked_bytes = encoded(&linked);
    let rec = ic::CreationRecord::parse(&linked_bytes).unwrap();
    assert!(rec.check_user_record(&user).is_ok());
    // Rebind each internally wrong but canonical UserRecord, so these reach semantic checks
    // rather than failing only the raw hash comparison.
    let mut revision = user.clone();
    put64(&mut revision, 24, 2);
    let mut disabled = user.clone();
    disabled[120] = ur::UserState::Disabled as u8;
    for bytes in [
        user_bytes(8, ReceivedSubjectKind::BootRoot),
        user_bytes(7, ReceivedSubjectKind::User),
        revision,
        disabled,
    ] {
        assert!(ur::UserRecord::parse(&bytes).is_ok());
        let mut bad = i;
        bad.user_record = raw_id(&bytes);
        let bad_log = encoded(&bad);
        assert_eq!(
            ic::CreationRecord::parse(&bad_log)
                .unwrap()
                .check_user_record(&bytes),
            Err(ic::Error::User)
        );
    }
    // A different valid record also fails against the original exact raw ID.
    let mut renamed = user.clone();
    renamed[136] = b'A';
    assert!(ur::UserRecord::parse(&renamed).is_ok());
    assert_eq!(rec.check_user_record(&renamed), Err(ic::Error::User));

    let mut managed = i;
    managed.kind = ic::CreationKind::Managed;
    let managed_user = user_bytes(7, ReceivedSubjectKind::User);
    let mut managed_hash = blake3::Hasher::new();
    managed_hash.update(b"ScriptOS RawStore Object v1\0");
    managed_hash.update(&managed_user);
    managed.user_record = *managed_hash.finalize().as_bytes();
    let managed_bytes = encoded(&managed);
    let mrec = ic::CreationRecord::parse(&managed_bytes).unwrap();
    assert!(mrec.check_user_record(&managed_user).is_ok());
    assert_eq!(mrec.check_user_record(&user), Err(ic::Error::User));
}

fn raw_id(bytes: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"ScriptOS RawStore Object v1\0");
    h.update(bytes);
    *h.finalize().as_bytes()
}

#[test]
fn ordinal_reservation_and_id_exhaustion_fail_without_wraparound() {
    let mut prepare = input(ic::Phase::Prepare, ic::CreationKind::Managed, u64::MAX, 42);
    prepare.previous = [1; 32];
    assert_eq!(ic::encode(&prepare, &mut [0; 176]), Err(ic::Error::Format));
    prepare.sequence = u64::MAX - 2;
    let older = encoded(&prepare);
    let older_record = ic::CreationRecord::parse(&older).unwrap();
    let mut terminal = prepare;
    terminal.phase = ic::Phase::Aborted;
    terminal.sequence = u64::MAX - 1;
    terminal.previous = older_record.raw_object_id();
    let newer = encoded(&terminal);
    assert_eq!(
        ic::check_successor(&older_record, &ic::CreationRecord::parse(&newer).unwrap()),
        Ok(())
    );

    terminal.sequence = 4;
    terminal.reserved_user_id = u64::MAX;
    let older = encoded(&terminal);
    let older_record = ic::CreationRecord::parse(&older).unwrap();
    prepare.sequence = 5;
    prepare.reserved_user_id = 1;
    prepare.previous = older_record.raw_object_id();
    let newer = encoded(&prepare);
    assert_eq!(
        ic::check_successor(&older_record, &ic::CreationRecord::parse(&newer).unwrap()),
        Err(ic::Error::Link)
    );
}
