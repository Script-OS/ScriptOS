use shared::package_manifest::{symlink_target, Error, MAX_SYMLINK_TARGET_BYTES};

#[test]
fn target_text_is_literal_and_bounded_in_utf8_bytes() {
    for target in [
        "x",
        "/",
        ".",
        "..",
        "../deps/answer/lib/answer.so",
        "/deps/missing",
        "a//b/../",
        "目录/资源",
        "$HOME/$(command)",
        "~/x",
        "https://example/x",
        "/proc/self/fd/7",
        "line\nbreak",
        "back\\slash",
    ] {
        assert_eq!(symlink_target(target.as_bytes()), Ok(target));
    }
    let maximum = "x".repeat(MAX_SYMLINK_TARGET_BYTES);
    assert_eq!(symlink_target(maximum.as_bytes()), Ok(maximum.as_str()));
    let unicode = "界".repeat(1365) + "x";
    assert_eq!(unicode.len(), MAX_SYMLINK_TARGET_BYTES);
    assert_eq!(symlink_target(unicode.as_bytes()), Ok(unicode.as_str()));
    assert_eq!(
        symlink_target((unicode + "x").as_bytes()),
        Err(Error::Capacity)
    );
}

#[test]
fn empty_nul_and_invalid_utf8_are_not_targets() {
    for bytes in [
        b"".as_slice(),
        b"a\0b",
        b"\0",
        b"\xff",
        b"\xc0\xaf",
        b"\xed\xa0\x80",
        b"\xe7\x95",
    ] {
        assert_eq!(symlink_target(bytes), Err(Error::Name));
    }
    let mut padded = vec![0];
    padded.extend_from_slice("目录/资源".as_bytes());
    assert_eq!(symlink_target(&padded[1..]), Ok("目录/资源"));
}

#[cfg(feature = "package-format")]
mod package {
    use super::*;
    use shared::package_manifest::{self as m, ManifestInput, Object, ObjectKind, PackageManifest};
    use shared::package_requirements::{self as cr, PackageContentRequirements, PackageVersion};
    use shared::package_service_requirements::{self as sr, PackageServiceRequirements};

    fn encode(objects: &[Object<'_>], output: &mut [u8]) -> Result<usize, Error> {
        let mut cb = [0; 24];
        cr::encode(&[], &mut cb).unwrap();
        let mut sb = [0; 24];
        sr::encode(&[], &mut sb).unwrap();
        m::encode(
            &ManifestInput {
                package_id: [1; 32],
                version: PackageVersion::new(1, 0, 0),
                objects,
                executables: &[],
                entries: &[],
                exports: &[],
                interfaces: &[],
                states: &[],
                aliases: &[],
                content: &PackageContentRequirements::parse(&cb).unwrap(),
                services: &PackageServiceRequirements::parse(&sb).unwrap(),
            },
            output,
        )
    }
    fn object(raw: &[u8]) -> Object<'_> {
        Object {
            path: "shortcut",
            kind: ObjectKind::Symlink,
            byte_length: raw.len() as u64,
            hash: m::object_hash(raw),
        }
    }
    #[test]
    fn independent_wire_preserves_link_type_length_and_original_hash() {
        let raw = b"../deps/answer/lib/answer.so";
        // Construct the complete 480-byte manifest independently of its encoder.
        let mut golden = [0u8; 480];
        golden[..8].copy_from_slice(b"SOSPKG01");
        golden[8..10].copy_from_slice(&1u16.to_le_bytes());
        golden[10..12].copy_from_slice(&128u16.to_le_bytes());
        golden[12..16].copy_from_slice(&480u32.to_le_bytes());
        golden[16..48].fill(1);
        golden[48..52].copy_from_slice(&1u32.to_le_bytes());
        golden[64..66].copy_from_slice(&1u16.to_le_bytes());
        golden[80..84].copy_from_slice(&24u32.to_le_bytes());
        golden[84..88].copy_from_slice(&24u32.to_le_bytes());
        golden[128..130].copy_from_slice(&8u16.to_le_bytes());
        golden[130..132].copy_from_slice(&9u16.to_le_bytes());
        golden[136..144].copy_from_slice(&(raw.len() as u64).to_le_bytes());
        golden[144..176].copy_from_slice(&m::object_hash(raw));
        golden[176..184].copy_from_slice(b"shortcut");
        for (offset, magic, record_bytes) in [(432, b"SOSCREQ1", 160u16), (456, b"SOSSREQ1", 56u16)]
        {
            golden[offset..offset + 8].copy_from_slice(magic);
            golden[offset + 8..offset + 10].copy_from_slice(&1u16.to_le_bytes());
            golden[offset + 10..offset + 12].copy_from_slice(&24u16.to_le_bytes());
            golden[offset + 12..offset + 16].copy_from_slice(&24u32.to_le_bytes());
            golden[offset + 20..offset + 22].copy_from_slice(&record_bytes.to_le_bytes());
        }
        let parsed = PackageManifest::parse(&golden).unwrap();
        assert_eq!(parsed.object(0), Some(object(raw)));
        parsed
            .check_objects(|i| (i == 0).then_some(raw.as_slice()))
            .unwrap();
        let mut actual = [0xa5; 485];
        assert_eq!(encode(&[object(raw)], &mut actual), Ok(480));
        assert_eq!(&actual[..480], &golden);
        assert_eq!(&actual[480..], &[0xa5; 5]);
        for kind in [0u16, 10, u16::MAX] {
            let mut bad = golden;
            bad[130..132].copy_from_slice(&kind.to_le_bytes());
            assert_eq!(PackageManifest::parse(&bad).err(), Some(Error::Kind));
        }
    }
    #[test]
    fn every_link_is_checked_even_without_an_export_or_a_resolvable_target() {
        for raw in [b"/deps/missing".as_slice(), b"shortcut", b"a\0b", b"\xff"] {
            let mut wire = [0; 480];
            encode(&[object(raw)], &mut wire).unwrap();
            let parsed = PackageManifest::parse(&wire).unwrap();
            assert_eq!(parsed.content().len(), 0);
            assert_eq!(parsed.counts()[1], 0);
            assert_eq!(
                parsed.check_objects(|_| Some(raw)),
                symlink_target(raw).map(|_| ())
            );
            assert_eq!(
                parsed.check_objects(|_| Some(b"other")),
                Err(Error::ObjectContent)
            );
        }
    }
    #[test]
    fn declared_bounds_and_prefix_conflicts_fail_before_encoding_writes() {
        for length in [0, 4097, u64::MAX] {
            let mut output = [0xa5; 480];
            let link = Object {
                byte_length: length,
                ..object(b"x")
            };
            assert!(encode(&[link], &mut output).is_err());
            assert_eq!(output, [0xa5; 480]);
            // Decoder sees the same invalid declaration after honest framing.
            encode(&[object(b"x")], &mut output).unwrap();
            output[136..144].copy_from_slice(&length.to_le_bytes());
            assert!(PackageManifest::parse(&output).is_err());
        }
        let parent = Object {
            path: "link",
            ..object(b"elsewhere")
        };
        let child = Object {
            path: "link/child",
            kind: ObjectKind::Content,
            ..object(b"x")
        };
        let mut output = [0xa5; 1024];
        assert_eq!(encode(&[parent, child], &mut output), Err(Error::Name));
        assert_eq!(output, [0xa5; 1024]);
        let maximum = vec![b'x'; 4096];
        let n = encode(&[object(&maximum)], &mut output).unwrap();
        PackageManifest::parse(&output[..n])
            .unwrap()
            .check_objects(|_| Some(&maximum))
            .unwrap();
    }
    #[test]
    fn target_text_and_entry_kind_both_change_package_identity() {
        let mut revisions = Vec::new();
        for (raw, kind) in [
            (b"/x".as_slice(), ObjectKind::Symlink),
            (b"//x", ObjectKind::Symlink),
            (b"/x", ObjectKind::Content),
        ] {
            let mut wire = [0; 480];
            encode(
                &[Object {
                    kind,
                    ..object(raw)
                }],
                &mut wire,
            )
            .unwrap();
            let parsed = PackageManifest::parse(&wire).unwrap();
            parsed.check_objects(|_| Some(raw)).unwrap();
            let digest = parsed.revision_digest();
            assert!(!revisions.contains(&digest));
            revisions.push(digest);
        }
    }
}
