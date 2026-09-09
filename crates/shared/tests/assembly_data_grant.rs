use shared::assembly_data_grant::{
    self as dg, DataGrantChoice, Error, Lifetime, ObjectKind, Owner, PrincipalRef,
};

fn put64(b: &mut [u8], at: usize, v: u64) {
    b[at..at + 8].copy_from_slice(&v.to_le_bytes());
}
fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

// Independently assembled wire image; this is deliberately not produced by encode().
fn golden() -> [u8; dg::BYTES] {
    let mut b = [0u8; dg::BYTES];
    put64(&mut b, 0, 11);
    put64(&mut b, 8, 22);
    put64(&mut b, 16, 33);
    put64(&mut b, 24, 44);
    put64(&mut b, 32, 55);
    put64(&mut b, 40, 66);
    put64(&mut b, 48, 77);
    put64(&mut b, 56, 88);
    put16(&mut b, 64, 4);
    put16(&mut b, 66, 5);
    b[68] = 1;
    b[69] = 1;
    b[70] = 1;
    b[71] = 1;
    put16(&mut b, 72, 0);
    put16(&mut b, 74, 1);
    b[76] = 1;
    b[77] = 0;
    b[80..84].copy_from_slice(b"src1");
    b[144..149].copy_from_slice(b"tgt01");
    b
}

fn base() -> DataGrantChoice<'static> {
    DataGrantChoice {
        source_workspace: 11,
        source_deployment: "src1",
        grant: 22,
        owner: Owner::User {
            workspace: 33,
            user: 44,
        },
        subject: PrincipalRef::User(55),
        target_workspace: 66,
        target_deployment: "tgt01",
        object: 77,
        kind: ObjectKind::File,
        directory_rights: 0,
        file_rights: dg::file::READ,
        stream_rights: dg::stream::BYTE_SOURCE,
        delegation_depth: 0,
        lifetime: Lifetime::Session,
        max_lease_ticks: 88,
    }
}

fn encoded(v: &DataGrantChoice<'_>) -> Vec<u8> {
    let mut b = vec![0u8; dg::BYTES];
    assert_eq!(v.encode(&mut b), Ok(dg::BYTES));
    b
}

#[test]
fn independent_golden_decodes_and_round_trips_exactly() {
    let b = golden();
    let v = DataGrantChoice::parse(&b).unwrap();
    assert_eq!(v, base());
    assert_eq!(encoded(&v), b);
}

#[test]
fn all_sixteen_owner_subject_kind_lifetime_combinations_round_trip() {
    for owner in [
        Owner::User {
            workspace: 33,
            user: 44,
        },
        Owner::Workspace { workspace: 33 },
    ] {
        for subject in [PrincipalRef::User(55), PrincipalRef::Group(55)] {
            for kind in [ObjectKind::File, ObjectKind::Directory] {
                for lifetime in [Lifetime::Session, Lifetime::ContinuousSource] {
                    let mut v = base();
                    v.owner = owner;
                    v.subject = subject;
                    v.kind = kind;
                    v.lifetime = lifetime;
                    if kind == ObjectKind::Directory {
                        v.directory_rights = dg::directory::LOOKUP | dg::directory::LIST;
                        v.file_rights = dg::file::READ;
                    }
                    let bytes = encoded(&v);
                    assert_eq!(DataGrantChoice::parse(&bytes).unwrap(), v);
                }
            }
        }
    }
}

#[test]
fn every_persistent_field_changes_canonical_bytes() {
    let v = base();
    let original = encoded(&v);
    let mut cases = Vec::new();
    let mut x = v;
    x.source_workspace += 1;
    cases.push(x);
    let mut x = v;
    x.source_deployment = "src2";
    cases.push(x);
    let mut x = v;
    x.grant += 1;
    cases.push(x);
    let mut x = v;
    x.owner = Owner::User {
        workspace: 34,
        user: 44,
    };
    cases.push(x);
    let mut x = v;
    x.owner = Owner::User {
        workspace: 33,
        user: 45,
    };
    cases.push(x);
    let mut x = v;
    x.owner = Owner::Workspace { workspace: 33 };
    cases.push(x);
    let mut x = v;
    x.owner = Owner::Workspace { workspace: 34 };
    cases.push(x);
    let mut x = v;
    x.subject = PrincipalRef::User(56);
    cases.push(x);
    let mut x = v;
    x.subject = PrincipalRef::Group(55);
    cases.push(x);
    let mut x = v;
    x.subject = PrincipalRef::Group(56);
    cases.push(x);
    let mut x = v;
    x.target_workspace += 1;
    cases.push(x);
    let mut x = v;
    x.target_deployment = "tgt02";
    cases.push(x);
    let mut x = v;
    x.object += 1;
    cases.push(x);
    let mut x = v;
    x.file_rights = dg::file::READ | dg::file::METADATA;
    cases.push(x);
    let mut x = v;
    x.stream_rights = 0;
    cases.push(x);
    let mut x = v;
    x.delegation_depth = 1;
    cases.push(x);
    let mut x = v;
    x.lifetime = Lifetime::ContinuousSource;
    cases.push(x);
    let mut x = v;
    x.max_lease_ticks += 1;
    cases.push(x);

    let mut directory = v;
    directory.kind = ObjectKind::Directory;
    directory.directory_rights = dg::directory::LOOKUP;
    directory.file_rights = 0;
    directory.stream_rights = 0;
    let directory_bytes = encoded(&directory);
    for rights in [
        dg::directory::LIST,
        dg::directory::METADATA,
        dg::directory::LOOKUP | dg::directory::LIST,
    ] {
        let mut changed = directory;
        changed.directory_rights = rights;
        assert_ne!(encoded(&changed), directory_bytes);
    }
    for x in cases {
        let bytes = encoded(&x);
        assert_ne!(bytes, original);
        assert_eq!(DataGrantChoice::parse(&bytes).unwrap(), x);
    }
}

fn assert_bad_key(mut bytes: [u8; dg::BYTES], length_at: usize, text_at: usize, text: &[u8]) {
    put16(&mut bytes, length_at, text.len() as u16);
    bytes[text_at..text_at + 64].fill(0);
    if text.len() <= 64 {
        bytes[text_at..text_at + text.len()].copy_from_slice(text);
    }
    assert_eq!(DataGrantChoice::parse(&bytes), Err(Error::Name));
}

#[test]
fn malformed_framing_tags_reserved_and_both_keys_are_rejected() {
    let b = golden();
    for n in [0, 1, dg::BYTES - 1] {
        assert_eq!(DataGrantChoice::parse(&b[..n]), Err(Error::Framing));
    }
    assert_eq!(
        DataGrantChoice::parse(&[0u8; dg::BYTES + 1]),
        Err(Error::Framing)
    );
    for at in [68, 69, 70, 71] {
        let mut x = b;
        x[at] = 0;
        assert_eq!(DataGrantChoice::parse(&x), Err(Error::Tag));
        x[at] = 9;
        assert_eq!(DataGrantChoice::parse(&x), Err(Error::Tag));
    }
    for at in [78, 79] {
        let mut x = b;
        x[at] = 1;
        assert_eq!(DataGrantChoice::parse(&x), Err(Error::Reserved));
    }
    let mut x = b;
    x[24] = 1;
    x[68] = 2;
    assert_eq!(DataGrantChoice::parse(&x), Err(Error::Reserved));

    for (length_at, text_at) in [(64, 80), (66, 144)] {
        assert_bad_key(b, length_at, text_at, b"");
        assert_bad_key(b, length_at, text_at, &[b'a'; 65]);
        assert_bad_key(b, length_at, text_at, &[0xc3, 0x28]);
        for bad in [b"\0", b"\x01", b"\x7f", b"/", b"\\"] {
            assert_bad_key(b, length_at, text_at, bad);
        }
        assert_bad_key(b, length_at, text_at, b".");
        assert_bad_key(b, length_at, text_at, b"..");
        let mut tail = b;
        let used = if text_at == 80 { 4 } else { 5 };
        tail[text_at + used] = 1;
        assert_eq!(DataGrantChoice::parse(&tail), Err(Error::Reserved));
    }
}

#[test]
fn zero_ids_lease_depth_and_workspace_owner_user_are_rejected_by_parse_and_validate() {
    let b = base();
    let mut invalid_identity = Vec::new();
    let mut x = b;
    x.source_workspace = 0;
    invalid_identity.push(x);
    let mut x = b;
    x.grant = 0;
    invalid_identity.push(x);
    let mut x = b;
    x.owner = Owner::User {
        workspace: 0,
        user: 1,
    };
    invalid_identity.push(x);
    let mut x = b;
    x.owner = Owner::User {
        workspace: 1,
        user: 0,
    };
    invalid_identity.push(x);
    let mut x = b;
    x.owner = Owner::Workspace { workspace: 0 };
    invalid_identity.push(x);
    let mut x = b;
    x.subject = PrincipalRef::User(0);
    invalid_identity.push(x);
    let mut x = b;
    x.subject = PrincipalRef::Group(0);
    invalid_identity.push(x);
    let mut x = b;
    x.target_workspace = 0;
    invalid_identity.push(x);
    let mut x = b;
    x.object = 0;
    invalid_identity.push(x);
    for x in invalid_identity {
        assert_eq!(x.validate(), Err(Error::Identity));
    }
    let mut x = b;
    x.max_lease_ticks = 0;
    assert_eq!(x.validate(), Err(Error::Lifetime));
    let mut x = b;
    x.delegation_depth = 9;
    assert_eq!(x.validate(), Err(Error::Lifetime));

    let check = |offset: usize, value: u64, error: Error, group: bool| {
        let mut bytes = encoded(&b);
        put64(&mut bytes, offset, value);
        if group {
            bytes[69] = 2;
        }
        assert_eq!(DataGrantChoice::parse(&bytes), Err(error));
    };
    check(0, 0, Error::Identity, false);
    check(8, 0, Error::Identity, false);
    check(16, 0, Error::Identity, false);
    check(24, 0, Error::Identity, false);
    let mut workspace_owner = encoded(&b);
    workspace_owner[68] = 2;
    put64(&mut workspace_owner, 16, 0);
    put64(&mut workspace_owner, 24, 0);
    assert_eq!(
        DataGrantChoice::parse(&workspace_owner),
        Err(Error::Identity)
    );
    check(32, 0, Error::Identity, false);
    check(32, 0, Error::Identity, true);
    check(40, 0, Error::Identity, false);
    check(48, 0, Error::Identity, false);
    check(56, 0, Error::Lifetime, false);
    let mut depth = encoded(&b);
    depth[77] = 9;
    assert_eq!(DataGrantChoice::parse(&depth), Err(Error::Lifetime));
}

#[test]
fn rights_dependency_failures_and_all_valid_positive_shapes() {
    // Each row violates one rule. Check both the typed value and wire consumer.
    let invalid = [
        (ObjectKind::File, 0, 0, 0),
        (ObjectKind::File, dg::directory::LOOKUP, dg::file::READ, 0),
        (ObjectKind::Directory, 0, 0, 0),
        (
            ObjectKind::Directory,
            dg::directory::LIST,
            dg::file::READ,
            0,
        ),
        (
            ObjectKind::Directory,
            dg::directory::LOOKUP | (1 << 10),
            0,
            0,
        ),
        (ObjectKind::File, 0, dg::file::READ | (1 << 7), 0),
        (ObjectKind::File, 0, dg::file::READ, 1 << 2),
        (
            ObjectKind::File,
            0,
            dg::file::METADATA,
            dg::stream::BYTE_SOURCE,
        ),
        (ObjectKind::File, 0, dg::file::MAP_READ, 0),
        (ObjectKind::File, 0, dg::file::READ, dg::stream::BYTE_SINK),
    ];
    for (kind, directory_rights, file_rights, stream_rights) in invalid {
        let x = DataGrantChoice {
            kind,
            directory_rights,
            file_rights,
            stream_rights,
            ..base()
        };
        assert_eq!(x.validate(), Err(Error::Rights), "{x:?}");
        let mut bytes = golden();
        bytes[70] = kind as u8;
        put16(&mut bytes, 72, directory_rights);
        put16(&mut bytes, 74, file_rights);
        bytes[76] = stream_rights;
        assert_eq!(DataGrantChoice::parse(&bytes), Err(Error::Rights), "{x:?}");
    }
    for (file_rights, stream_rights) in [
        (dg::file::READ | dg::file::MAP_READ, 0),
        (dg::file::READ, dg::stream::BYTE_SOURCE),
        (dg::file::APPEND, dg::stream::BYTE_SINK),
        (dg::file::WRITE, dg::stream::BYTE_SINK),
        (dg::file::METADATA, 0),
        (dg::file::TRUNCATE, 0),
        (dg::file::FLUSH, 0),
        (dg::file::ALL, dg::stream::ALL),
    ] {
        let x = DataGrantChoice {
            file_rights,
            stream_rights,
            ..base()
        };
        assert_eq!(DataGrantChoice::parse(&encoded(&x)).unwrap(), x);
    }
    for directory_rights in [
        dg::directory::LOOKUP,
        dg::directory::METADATA,
        dg::directory::LIST,
        dg::directory::READ_LINK,
        dg::directory::CREATE_FILE,
        dg::directory::CREATE_DIRECTORY,
        dg::directory::CREATE_SYMLINK,
        dg::directory::UNLINK,
        dg::directory::RENAME_SOURCE,
        dg::directory::RENAME_DESTINATION,
    ] {
        let x = DataGrantChoice {
            kind: ObjectKind::Directory,
            directory_rights,
            file_rights: 0,
            stream_rights: 0,
            ..base()
        };
        assert_eq!(DataGrantChoice::parse(&encoded(&x)).unwrap(), x);
    }
    // A second independent wire sample fixes every rights bit and the depth ceiling.
    let mut bytes = golden();
    bytes[70] = 2;
    put16(&mut bytes, 72, 1023);
    put16(&mut bytes, 74, 127);
    bytes[76] = 3;
    bytes[77] = 8;
    let x = DataGrantChoice {
        kind: ObjectKind::Directory,
        directory_rights: dg::directory::ALL,
        file_rights: dg::file::ALL,
        stream_rights: dg::stream::ALL,
        delegation_depth: dg::MAX_DELEGATION_DEPTH,
        ..base()
    };
    assert_eq!(DataGrantChoice::parse(&bytes).unwrap(), x);
    assert_eq!(encoded(&x), bytes);
}

#[test]
fn sixty_four_byte_keys_and_unicode_are_byte_preserved_without_folding() {
    let source = "é".repeat(32);
    let target = format!("{}{}", "e\u{301}".repeat(16), "e".repeat(16));
    assert_eq!(source.len(), 64);
    assert_eq!(target.len(), 64);
    let v = DataGrantChoice {
        source_deployment: &source,
        target_deployment: &target,
        ..base()
    };
    let bytes = encoded(&v);
    assert_eq!(DataGrantChoice::parse(&bytes).unwrap(), v);
    for (left, right) in [
        ("A", "a"),
        ("é", "e\u{301}"),
        ("key", " key"),
        ("key", "key "),
    ] {
        let mut x = base();
        x.source_deployment = left;
        let a = encoded(&x);
        x.source_deployment = right;
        assert_ne!(a, encoded(&x));
        x = base();
        x.target_deployment = left;
        let a = encoded(&x);
        x.target_deployment = right;
        assert_ne!(a, encoded(&x));
    }
}

#[test]
fn encode_is_zero_write_on_error_and_preserves_tail_on_success() {
    let mut short = [0xA5u8; dg::BYTES - 1];
    assert_eq!(base().encode(&mut short), Err(Error::OutputTooSmall));
    assert!(short.iter().all(|x| *x == 0xA5));
    let mut out = vec![0xCCu8; dg::BYTES + 7];
    assert_eq!(base().encode(&mut out), Ok(dg::BYTES));
    assert!(out[dg::BYTES..].iter().all(|x| *x == 0xCC));
    let mut bad = base();
    bad.file_rights = 0;
    let mut out = vec![0x5Au8; dg::BYTES + 1];
    assert_eq!(bad.encode(&mut out), Err(Error::Rights));
    assert!(out.iter().all(|x| *x == 0x5A));
}
