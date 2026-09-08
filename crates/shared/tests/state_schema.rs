use shared::state_schema::{
    encode, Error, Field, StateSchema, FIELD_COUNT, MAX_BYTES, MAX_FIELD_BYTES,
};
const GOLDEN: &[u8] = include_bytes!("fixtures/state-schema-v1.bin");
const FIELDS: [&str; FIELD_COUNT] = [
    "counter.dat is exactly 16 bytes: ASCII SOSCNT01 followed by one little-endian u64 counter.\n",
    "Only counter.dat is present; its magic and length are exact; the counter is an unsigned value.\n",
    "An empty branch initializes counter.dat with counter zero in one state transaction.\n",
    "Only this exact schema is supported; a format revision number alone never grants compatibility.\n",
    "A selected migration entry may copy verified same-schema state; it must reject other schemas and leave the old branch unchanged on failure.\n",
    "One branch write lease is required; the package serializes counter updates and rejects u64 overflow.\n",
];
const KEYS: [Field; FIELD_COUNT] = [
    Field::Layout,
    Field::Invariants,
    Field::Initialization,
    Field::Compatibility,
    Field::Migration,
    Field::Concurrency,
];
#[test]
fn independent_counter_declaration_round_trips_without_normalizing_text() {
    let schema = StateSchema::parse(GOLDEN).unwrap();
    assert_eq!(schema.format_revision(), 1);
    for (key, text) in KEYS.into_iter().zip(FIELDS) {
        assert_eq!(schema.field(key), text);
    }
    let mut output = vec![0xa5; GOLDEN.len() + 5];
    let n = encode(1, FIELDS, &mut output).unwrap();
    assert_eq!(&output[..n], GOLDEN);
    assert_eq!(&output[n..], &[0xa5; 5]);
    let mut unaligned = vec![0];
    unaligned.extend_from_slice(GOLDEN);
    assert_eq!(
        StateSchema::parse(&unaligned[1..]).unwrap().as_bytes(),
        GOLDEN
    );
    // UTF-8 byte lengths, indentation and embedded LF are preserved verbatim.
    let mut fields = FIELDS;
    fields[0] = "计数器格式：\n  unsigned u64, little-endian.\n";
    let n = encode(2, fields, &mut output).unwrap();
    assert_eq!(
        StateSchema::parse(&output[..n])
            .unwrap()
            .field(Field::Layout),
        fields[0]
    );
}
#[test]
fn truncated_headers_fields_and_noncanonical_framing_are_rejected() {
    for n in 0..GOLDEN.len() {
        assert!(StateSchema::parse(&GOLDEN[..n]).is_err(), "prefix {n}");
    }
    for (offset, value, error) in [
        (0, b'X', Error::Framing),
        (8, 2, Error::Framing),
        (10, 23, Error::Framing),
        (16, 0, Error::Revision),
        (20, 5, Error::Framing),
        (22, 1, Error::Reserved),
        (23, 1, Error::Reserved),
    ] {
        let mut bad = GOLDEN.to_vec();
        bad[offset] = value;
        assert_eq!(StateSchema::parse(&bad).err(), Some(error));
    }
    for length in [0, MAX_FIELD_BYTES as u32 + 1, u32::MAX] {
        let mut bad = GOLDEN.to_vec();
        bad[24..28].copy_from_slice(&length.to_le_bytes());
        assert_eq!(StateSchema::parse(&bad).err(), Some(Error::Field));
    }
    let mut trailing = GOLDEN.to_vec();
    trailing.push(0);
    let n = trailing.len() as u32;
    trailing[12..16].copy_from_slice(&n.to_le_bytes());
    assert_eq!(StateSchema::parse(&trailing).err(), Some(Error::Framing));
    let mut short = GOLDEN[..GOLDEN.len() - 1].to_vec();
    let n = short.len() as u32;
    short[12..16].copy_from_slice(&n.to_le_bytes());
    assert_eq!(StateSchema::parse(&short).err(), Some(Error::Framing));
    let mut invalid_utf8 = GOLDEN.to_vec();
    invalid_utf8[28] = 0xff;
    assert_eq!(StateSchema::parse(&invalid_utf8).err(), Some(Error::Field));
}
#[test]
fn bad_text_and_late_encoder_failure_never_change_output() {
    for text in [
        "",
        "\n",
        " \n",
        "no final LF",
        "extra LF\n\n",
        "bad\r\n",
        "tab\ttext\n",
        "nul\0text\n",
        "line \nnext\n",
        "del\u{7f}\n",
    ] {
        let mut fields = FIELDS;
        fields[5] = text;
        let mut output = [0xa5; 1024];
        assert_eq!(encode(1, fields, &mut output), Err(Error::Field));
        assert_eq!(output, [0xa5; 1024]);
        // Exercise parser text checks independently of the encoder rejection.
        let last = GOLDEN.len() - FIELDS[5].len() - 4;
        let mut raw = GOLDEN[..last].to_vec();
        raw.extend_from_slice(&(text.len() as u32).to_le_bytes());
        raw.extend_from_slice(text.as_bytes());
        let n = raw.len() as u32;
        raw[12..16].copy_from_slice(&n.to_le_bytes());
        assert_eq!(StateSchema::parse(&raw).err(), Some(Error::Field));
    }
    let mut output = [0xa5; 16];
    assert_eq!(encode(1, FIELDS, &mut output), Err(Error::OutputTooSmall));
    assert_eq!(encode(0, FIELDS, &mut output), Err(Error::Revision));
    assert_eq!(output, [0xa5; 16]);
}
#[test]
fn field_and_total_ceiling_are_exact() {
    let text = "x".repeat(MAX_FIELD_BYTES - 1) + "\n";
    let mut output = vec![0xa5; MAX_BYTES + 1];
    let n = encode(u32::MAX, [&text; FIELD_COUNT], &mut output).unwrap();
    assert_eq!(n, MAX_BYTES);
    assert_eq!(
        StateSchema::parse(&output[..n]).unwrap().format_revision(),
        u32::MAX
    );
    assert_eq!(output[n], 0xa5);
    let too_big = "x".repeat(MAX_FIELD_BYTES) + "\n";
    let before = output.clone();
    assert_eq!(
        encode(1, [&too_big; FIELD_COUNT], &mut output),
        Err(Error::Field)
    );
    assert_eq!(output, before);
    assert_eq!(StateSchema::parse(&output).err(), Some(Error::Framing));
}
#[cfg(feature = "package-format")]
#[test]
fn schema_digest_binds_revision_and_every_field_in_its_own_domain() {
    let schema = StateSchema::parse(GOLDEN).unwrap();
    let expected = schema.digest();
    let mut preimage = b"ScriptOS State Schema v1\0".to_vec();
    preimage.extend_from_slice(&(GOLDEN.len() as u64).to_le_bytes());
    preimage.extend_from_slice(GOLDEN);
    assert_eq!(expected, *blake3::hash(&preimage).as_bytes());
    assert_ne!(expected, shared::package_manifest::object_hash(GOLDEN));
    for i in 0..=FIELD_COUNT {
        let mut fields = FIELDS;
        if i < FIELD_COUNT {
            fields[i] = "A different complete declaration.\n";
        }
        let mut output = vec![0; 2048];
        let n = encode(if i == FIELD_COUNT { 2 } else { 1 }, fields, &mut output).unwrap();
        assert_ne!(expected, StateSchema::parse(&output[..n]).unwrap().digest());
    }
}
#[cfg(feature = "package-format")]
#[test]
fn complete_manifest_checks_state_schema_contents_even_without_a_state_reference() {
    use shared::package_manifest::{
        self as manifest, ManifestInput, Object, ObjectKind, PackageManifest, State, StateScope,
    };
    use shared::package_requirements::{
        self as requirements, PackageContentRequirements, PackageVersion,
    };
    use shared::package_service_requirements::{self as services, PackageServiceRequirements};
    let mut cr = [0; requirements::HEADER_BYTES];
    requirements::encode(&[], &mut cr).unwrap();
    let mut sr = [0; services::HEADER_BYTES];
    services::encode(&[], &mut sr).unwrap();
    let content = PackageContentRequirements::parse(&cr).unwrap();
    let service = PackageServiceRequirements::parse(&sr).unwrap();
    let mut broken = GOLDEN.to_vec();
    broken[22] = 1;
    let state = [State {
        scope: StateScope::User,
        schema_object: 0,
        migration_entry: None,
    }];
    for states in [&state[..], &[][..]] {
        for raw in [GOLDEN, broken.as_slice()] {
            // Even the malformed schema is honestly rehashed into this manifest,
            // so a Contract error cannot be attributed to stale object bytes.
            let objects = [Object {
                path: "state/schema",
                kind: ObjectKind::StateSchema,
                byte_length: raw.len() as u64,
                hash: manifest::object_hash(raw),
            }];
            let input = ManifestInput {
                package_id: [1; 32],
                version: PackageVersion::new(1, 0, 0),
                objects: &objects,
                executables: &[],
                entries: &[],
                exports: &[],
                interfaces: &[],
                states,
                aliases: &[],
                content: &content,
                services: &service,
            };
            let mut bytes = vec![0; 1024];
            let n = manifest::encode(&input, &mut bytes).unwrap();
            let m = PackageManifest::parse(&bytes[..n]).unwrap();
            assert_eq!(
                m.check_objects(|i| (i == 0).then_some(raw)),
                if raw == GOLDEN {
                    Ok(())
                } else {
                    Err(manifest::Error::Contract)
                }
            );
        }
    }
}
