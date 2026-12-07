//! 宿主打包器。文本清单的路径由调用方相对清单目录解析。

extern crate std;

use super::*;
use crate::schema::text_tag;
use std::{
    format, io,
    string::{String, ToString},
    vec::Vec,
};

pub const HEADER: &str = "name version carrier provides deps caps payload";
pub const CAP_NAMES: &[(&str, u32)] = &[
    ("store_read", CAP_STORE_READ),
    ("ipc_use", CAP_IPC_USE),
    ("fs_read", CAP_FS_READ),
    ("fs_write", CAP_FS_WRITE),
    ("safe_access", CAP_SAFE_ACCESS),
];

fn items(field: &str) -> impl Iterator<Item = &str> {
    field.split(',').filter(move |_| field != "-")
}

fn key_list(field: &str) -> Result<Vec<u32>, String> {
    let mut keys = Vec::new();
    for key in items(field) {
        let tag = text_tag(key.as_bytes()).ok_or_else(|| format!("invalid service key {key:?}"))?;
        let tag = u32::from_le_bytes(tag);
        if keys.len() == MAX_KEYS || keys.contains(&tag) {
            return Err(format!("too many or repeated service keys in {field}"));
        }
        keys.push(tag);
    }
    Ok(keys)
}

fn caps(field: &str) -> Result<u32, String> {
    let mut mask = 0;
    for name in items(field) {
        let (_, bit) = CAP_NAMES
            .iter()
            .find(|(key, _)| *key == name)
            .ok_or_else(|| format!("unknown capability {name:?}"))?;
        mask |= bit;
    }
    Ok(mask)
}

fn metadata(
    name: &str,
    version: &str,
    carrier: Carrier,
    provides: &str,
    deps: &str,
    capabilities: &str,
) -> Result<Vec<u8>, String> {
    if !valid_name(name) {
        return Err(format!("invalid /pkg name {name:?}"));
    }
    let ver_len = u8::try_from(version.len()).map_err(|_| "version exceeds 255 bytes")?;
    let p = key_list(provides)?;
    let d = key_list(deps)?;
    let mut bytes = Vec::from([
        name.len() as u8,
        ver_len,
        carrier as u8,
        p.len() as u8,
        d.len() as u8,
    ]);
    bytes.extend_from_slice(&caps(capabilities)?.to_le_bytes());
    for key in p.iter().chain(&d) {
        bytes.extend_from_slice(&key.to_le_bytes());
    }
    bytes.extend_from_slice(name.as_bytes());
    bytes.extend_from_slice(version.as_bytes());
    Ok(bytes)
}

/// 按清单顺序输出活动候选，内容首次出现时插入载荷表。输出前检查来宾解码结果。
pub fn build(
    source: &str,
    graph: &[u8],
    mut load: impl FnMut(&str) -> io::Result<Vec<u8>>,
) -> Result<Vec<u8>, String> {
    let mut lines = source
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'));
    if !lines
        .next()
        .is_some_and(|s| s.split_whitespace().eq(HEADER.split_whitespace()))
    {
        return Err(format!("expected header {HEADER:?}"));
    }
    let mut entries = Vec::new();
    let mut blobs: Vec<([u8; 32], Vec<u8>)> = Vec::new();
    let mut identities = Vec::new();
    let mut size = HEADER_LEN;
    for line in lines {
        let [name, version, kind, provides, deps, caps, path]: [&str; 7] = line
            .split_whitespace()
            .collect::<Vec<_>>()
            .try_into()
            .map_err(|_| format!("expected seven columns: {line}"))?;
        if identities.len() == MAX_CANDIDATES {
            return Err("too many packages".into());
        }
        if identities.contains(&(name, version)) {
            return Err(format!("duplicate package {name} {version}"));
        }
        identities.push((name, version));
        let carrier = match kind {
            "elf" => Carrier::Elf,
            "wasm" => Carrier::Wasm,
            _ => return Err(format!("unknown carrier {kind}")),
        };
        let meta = metadata(name, version, carrier, provides, deps, caps)?;
        let bytes = load(path).map_err(|e| format!("{path}: {e}"))?;
        let valid = match carrier {
            Carrier::Elf => {
                crate::elf::ElfPlan::parse(&bytes, crate::elf::PIE_DEFAULT_BASE).is_ok()
            }
            Carrier::Wasm => crate::wasm::parse(&bytes).is_ok(),
        };
        if !valid {
            return Err(format!("{name}: invalid {kind} carrier at {path}"));
        }
        let digest = content_digest(&bytes);
        let i = match blobs.iter().position(|(d, _)| *d == digest) {
            Some(i) => i,
            None => {
                size += 4 + 32 + bytes.len();
                blobs.push((digest, bytes));
                blobs.len() - 1
            }
        };
        size += 4 + 1 + 32 + meta.len();
        if size > CAPACITY {
            return Err("package image exceeds shared cache slot".into());
        }
        let mut record = Vec::from([i as u8]);
        record.extend_from_slice(&revision(&meta, &digest));
        record.extend_from_slice(&meta);
        entries.push(record);
    }
    let mut image = Vec::with_capacity(size);
    image.extend_from_slice(MAGIC);
    image.extend_from_slice(&(size as u32).to_le_bytes());
    image.extend_from_slice(&[blobs.len() as u8, entries.len() as u8]);
    image.extend_from_slice(&0u32.to_le_bytes());
    let mut offset = HEADER_LEN + (blobs.len() + entries.len()) * 4;
    for len in blobs
        .iter()
        .map(|(_, b)| 32 + b.len())
        .chain(entries.iter().map(Vec::len))
    {
        image.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += len;
    }
    for (digest, bytes) in blobs {
        image.extend_from_slice(&digest);
        image.extend_from_slice(&bytes);
    }
    for record in entries {
        image.extend_from_slice(&record);
    }
    let catalog = Catalog::parse(&image)
        .filter(|c| c.verify())
        .ok_or_else(|| "generated package image failed verification".to_string())?;
    let mask = catalog
        .graph_mask(graph)
        .map_err(|err| format!("invalid initial graph: {err:?}"))?;
    image[INITIAL_OFF..HEADER_LEN].copy_from_slice(&mask.to_le_bytes());
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;

    // (module (func (export "run")))
    const WASM: &[u8] = b"\0asm\x01\0\0\0\x01\x04\x01\x60\0\0\x03\x02\x01\0\x07\x07\x01\x03run\0\0\x0a\x04\x01\x02\0\x0b";
    const ROW: &str = "consumer 1.0 wasm - prod fs_read a.wasm";

    fn compile(rows: &str) -> Result<Vec<u8>, String> {
        build(&format!("{HEADER}\n{rows}\n"), b"", |_| Ok(WASM.to_vec()))
    }

    #[test]
    fn initial_and_live_graphs_select_exact_candidates() {
        use shared::Error;
        let src = format!("{HEADER}\ntool 2 wasm alt - - file\ntool 1 wasm old - - file\nother 1 wasm - old - file");
        let graph = b"# initial graph\r\n\n  tool\t1\r\nother 1\n";
        let image = build(&src, graph, |_| Ok(WASM.to_vec())).unwrap();
        let c = Catalog::parse(&image).unwrap();
        assert_eq!(c.initial_mask(), 0b110);
        assert_eq!(c.graph_mask(graph), Ok(0b110));
        assert_eq!(c.find_active("tool", c.initial_mask()).unwrap().0, 1);
        let alternate = c.graph_mask(b"tool 2").unwrap();
        assert_eq!(c.find_active("tool", alternate).unwrap().0, 0);
        assert_eq!(c.stable_name_id("tool"), Some(1));
        assert_eq!(c.stable_name_id("other"), Some(3));
        assert!(c.find_active("tool", 0).is_none());
        assert_eq!(c.graph_mask(b"\r\n  # only comment"), Ok(0));
        assert_eq!(c.graph_mask(b"tool 9"), Err(Error::NotFound));
        for graph in [
            &b"tool 1\ntool 2"[..],
            b"tool 1\ntool 1",
            b"tool",
            b"tool 1 extra",
            b"\xff",
        ] {
            assert_eq!(c.graph_mask(graph), Err(Error::InvalidArg));
        }
        assert_eq!(c.validate_mask(0b011), Err(Error::InvalidArg));
        assert_eq!(c.validate_mask(0b1000), Err(Error::InvalidArg));
        let prior_revision = c.get(1).unwrap().revision;
        let reordered = format!("{HEADER}\ntool 1 wasm old - - file\nother 1 wasm - old - file\ntool 2 wasm alt - - file");
        let swapped = build(&reordered, b"tool 2", |_| Ok(WASM.to_vec())).unwrap();
        let updated = Catalog::parse(&swapped).unwrap();
        assert_eq!(updated.initial_mask(), 1 << 2);
        assert_eq!(updated.get(0).unwrap().revision, prior_revision);
        assert!(build(&src, b"tool 1\ntool 2", |_| Ok(WASM.to_vec())).is_err());
        let mut invalid = image;
        invalid[INITIAL_OFF..HEADER_LEN].copy_from_slice(&3u32.to_le_bytes());
        assert!(Catalog::parse(&invalid).is_none());
    }

    #[test]
    fn saved_selection_matches_revisions_across_catalog_rebuilds() {
        let other = "provider 2 wasm prod - - b.wasm";
        let original = compile(&format!("{ROW}\n{other}")).unwrap();
        let revision = Catalog::parse(&original).unwrap().get(0).unwrap().revision;

        let reordered = compile(&format!("{other}\n{ROW}")).unwrap();
        let catalog = Catalog::parse(&reordered).unwrap();
        assert_eq!(catalog.mask_for_revisions([&revision].into_iter()), Ok(2));
        assert_eq!(catalog.mask_for_revisions([].into_iter()), Ok(0));
        assert_eq!(
            catalog.mask_for_revisions([&revision, &revision].into_iter()),
            Err(shared::Error::InvalidArg)
        );

        let changed = compile(&ROW.replace("fs_read", "fs_write")).unwrap();
        let catalog = Catalog::parse(&changed).unwrap();
        assert_eq!(
            catalog.mask_for_revisions([&revision].into_iter()),
            Err(shared::Error::NotFound)
        );
    }

    #[test]
    fn slot_31_and_four_active_packages_do_not_grow_catalog_storage() {
        let mut rows = (0..MAX_CANDIDATES)
            .map(|i| format!("n{i} 1 wasm - - - f"))
            .collect::<Vec<_>>()
            .join("\n");
        let image = compile(&rows).unwrap();
        let c = Catalog::parse(&image).unwrap();
        assert_eq!(c.graph_mask(b"n31 1\nn30 1\nn29 1\nn28 1"), Ok(0xf000_0000));
        assert_eq!(
            c.graph_mask(b"n31 1\nn30 1\nn29 1\nn28 1\nn0 1"),
            Err(shared::Error::NoSpace)
        );
        assert_eq!(c.find_active("n31", 1 << 31).unwrap().0, 31);
        assert!(c.get(32).is_none() && c.get(usize::MAX).is_none());
        assert!(core::mem::size_of::<Catalog>() <= 6 * core::mem::size_of::<usize>());
        rows.push_str("\ntoo_many 1 wasm - - - f");
        assert!(compile(&rows).is_err());
    }

    #[test]
    fn aliases_share_borrowed_code_and_keep_independent_manifests() {
        let rows = format!("{ROW}\nprovider 2 wasm prod reg,blk ipc_use,fs_write b.wasm");
        let image = compile(&rows).unwrap();
        assert_eq!(image, compile(&rows).unwrap());
        let c = Catalog::parse(&image).unwrap();
        assert!(c.verify());
        assert_eq!(c.len(), 2);
        let (i, consumer) = c.find_version("consumer", "1.0").unwrap();
        let provider = c.get(1).unwrap();
        assert_eq!(i, 0);
        assert!(c.get(2).is_none() && c.find_version("missing", "1").is_none());
        assert_eq!(consumer.image, WASM);
        assert_eq!(consumer.image.as_ptr(), provider.image.as_ptr());
        assert_eq!(consumer.digest, *lore_store::chunk_address(WASM).as_bytes());
        assert_ne!(consumer.revision, provider.revision);
        assert_eq!((consumer.version, provider.version), ("1.0", "2"));
        assert_eq!(consumer.d_keys[0], provider.p_keys[0]);
        assert_eq!(provider.d_keys[0].to_le_bytes(), *b"reg ");
        assert_eq!(provider.d_keys[1].to_le_bytes(), *b"blk ");
        assert_eq!((provider.p_count, provider.d_count), (1, 2));
        assert_eq!(provider.caps, CAP_IPC_USE | CAP_FS_WRITE);
        assert_eq!(provider.carrier, Carrier::Wasm);
        for change in [
            ROW.replace("consumer", "other"),
            ROW.replace("1.0", "1.1"),
            ROW.replace(" - ", " xyz "),
            ROW.replace("prod", "base"),
            ROW.replace("fs_read", "fs_write"),
        ] {
            let other = compile(&change).unwrap();
            let revised = Catalog::parse(&other).unwrap().get(0).unwrap();
            assert_ne!(revised.revision, consumer.revision);
        }
    }

    #[test]
    fn malformed_or_modified_image_is_rejected() {
        let image = compile(ROW).unwrap();
        for n in 0..image.len() {
            assert!(Catalog::parse(&image[..n]).is_none());
        }
        let mut bad_index = image.clone();
        let p = Catalog::parse(&image).unwrap().get(0).unwrap();
        let code_start = p.image.as_ptr() as usize - image.as_ptr() as usize;
        bad_index[code_start + WASM.len()] = 1;
        assert!(Catalog::parse(&bad_index).is_none());
        let mut bad_offset = image.clone();
        bad_offset[HEADER_LEN..HEADER_LEN + 4].copy_from_slice(&0u32.to_le_bytes());
        assert!(Catalog::parse(&bad_offset).is_none());
        bad_offset.copy_from_slice(&image);
        bad_offset[HEADER_LEN + 4..HEADER_LEN + 8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Catalog::parse(&bad_offset).is_none());
        for pos in [code_start - 1, code_start + WASM.len() - 1, image.len() - 1] {
            let mut edited = image.clone();
            edited[pos] ^= 1;
            assert!(!Catalog::parse(&edited).unwrap().verify());
        }
        let mut extra = image;
        extra.push(0);
        assert!(Catalog::parse(&extra).is_none());

        // 两份独立有效的清单使用同一身份，也必须在来宾装配前被拒。
        let mut duplicate = compile(&format!("{ROW}\n{}", ROW.replace("1.0", "2.0"))).unwrap();
        let catalog = Catalog::parse(&duplicate).unwrap();
        let first = catalog.offset(catalog.blob_count).unwrap();
        let second = catalog.offset(catalog.blob_count + 1).unwrap();
        duplicate.copy_within(first..second, second);
        assert!(!Catalog::parse(&duplicate).unwrap().verify());
    }

    #[test]
    fn host_rejects_invalid_declarations_and_carriers() {
        assert!(Catalog::parse(&compile("").unwrap()).unwrap().is_empty());
        let longest_name = "a".repeat(120);
        assert_eq!(
            format!("/safe/{longest_name}/x").len(),
            shared::app_fs::PATH_MAX
        );
        assert!(compile(&format!("{longest_name} 1 wasm - - - mod")).is_ok());
        assert!(compile(&format!("{longest_name}a 1 wasm - - - mod")).is_err());
        for row in [
            "a 1 wasm - - -",
            "../x 1 wasm - - - mod",
            ". 1 wasm - - - mod",
            "x 1 wasm tag,tag - - mod",
            "x 1 wasm - toolong - mod",
            "x 1 wasm - a,b,c,d,e - mod",
            "x 1 wasm - - root mod",
            "x 1 elf - - - wasm",
            "x 1 flat - - - mod",
            "x 1 wasm - - - mod\nx 1 wasm - - - mod",
        ] {
            assert!(compile(row).is_err(), "{row}");
        }
        assert!(build(&format!("{HEADER}\n{ROW}"), b"", |_| Ok(vec![0; 8])).is_err());
    }

    #[test]
    fn large_wasm_payloads_are_bounded_by_the_shared_slot() {
        // 自定义段含空名称及任意字节，便于构造超过一次 VFS 整读上限的有效载体。
        fn padded_module(n: usize) -> Vec<u8> {
            let mut bytes = WASM.to_vec();
            bytes.push(0);
            let mut len = n;
            while len >= 128 {
                bytes.push((len as u8 & 127) | 128);
                len >>= 7;
            }
            bytes.push(len as u8);
            bytes.resize(bytes.len() + n, 0);
            bytes
        }
        let manifest = format!("{HEADER}\n{ROW}");
        let bytes = padded_module(shared::app_fs::CAPACITY);
        let image = build(&manifest, b"", |_| Ok(bytes.clone())).unwrap();
        assert_eq!(Catalog::parse(&image).unwrap().get(0).unwrap().image, bytes);
        assert!(build(&manifest, b"", |_| Ok(padded_module(CAPACITY))).is_err());
    }
}
