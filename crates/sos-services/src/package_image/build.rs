//! 宿主打包器（v3）。文本清单的路径由调用方相对清单目录解析，
//! 支持在标准 7 列之后附带可选 `source=<id>` 与 `tenants=all|ws:<id>[,ws:<id>...]` 属性。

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

fn parse_tenants(spec: &str) -> Result<u32, String> {
    if spec == "all" {
        return Ok(u32::MAX);
    }
    let mut mask = 0u32;
    for tok in spec.split(',') {
        let id_str = tok
            .strip_prefix("ws:")
            .ok_or_else(|| format!("invalid tenant token {tok:?} (expected all or ws:<id>)"))?;
        let ws_id: u32 = id_str
            .parse()
            .map_err(|_| format!("invalid workspace id in {tok:?}"))?;
        if ws_id >= 32 {
            return Err(format!("workspace id out of range in {tok:?}"));
        }
        mask |= 1u32 << ws_id;
    }
    if mask == 0 {
        return Err("empty tenant mask".into());
    }
    Ok(mask)
}

fn parse_attrs<'a>(extras: &[&'a str]) -> Result<(&'a str, u32), String> {
    let mut source: Option<&'a str> = None;
    let mut tenants: Option<u32> = None;
    for &tok in extras {
        if let Some(val) = tok.strip_prefix("source=") {
            if source.is_some() {
                return Err(format!("duplicate source attribute {tok:?}"));
            }
            if !valid_source(val) {
                return Err(format!("invalid source identifier {val:?}"));
            }
            source = Some(val);
        } else if let Some(val) = tok.strip_prefix("tenants=") {
            if tenants.is_some() {
                return Err(format!("duplicate tenants attribute {tok:?}"));
            }
            tenants = Some(parse_tenants(val)?);
        } else {
            return Err(format!("unknown manifest attribute {tok:?}"));
        }
    }
    Ok((source.unwrap_or(OFFICIAL_SOURCE), tenants.unwrap_or(u32::MAX)))
}

#[allow(clippy::too_many_arguments)]
fn metadata(
    source: &str,
    name: &str,
    version: &str,
    carrier: Carrier,
    provides: &str,
    deps: &str,
    capabilities: &str,
    tenant_mask: u32,
) -> Result<Vec<u8>, String> {
    if !valid_identity(source, name) {
        return Err(format!("invalid /pkg identity {source}/{name}"));
    }
    if tenant_mask == 0 {
        return Err(format!("empty tenant_mask for {source}/{name}"));
    }
    let src_len = u8::try_from(source.len()).map_err(|_| "source exceeds 255 bytes")?;
    let ver_len = u8::try_from(version.len()).map_err(|_| "version exceeds 255 bytes")?;
    let p = key_list(provides)?;
    let d = key_list(deps)?;
    let mut bytes = Vec::from([
        src_len,
        name.len() as u8,
        ver_len,
        carrier as u8,
        p.len() as u8,
        d.len() as u8,
    ]);
    bytes.extend_from_slice(&caps(capabilities)?.to_le_bytes());
    bytes.extend_from_slice(&tenant_mask.to_le_bytes());
    for key in p.iter().chain(&d) {
        bytes.extend_from_slice(&key.to_le_bytes());
    }
    bytes.extend_from_slice(source.as_bytes());
    bytes.extend_from_slice(name.as_bytes());
    bytes.extend_from_slice(version.as_bytes());
    Ok(bytes)
}

/// 按清单顺序输出活动候选，内容首次出现时插入载荷表。输出前检查来宾解码结果。
pub fn build(
    source_manifest: &str,
    graph: &[u8],
    mut load: impl FnMut(&str) -> io::Result<Vec<u8>>,
) -> Result<Vec<u8>, String> {
    let mut lines = source_manifest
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
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 7 {
            return Err(format!("expected at least seven columns: {line}"));
        }
        let [name, version, kind, provides, deps, caps_field, path] = [
            cols[0], cols[1], cols[2], cols[3], cols[4], cols[5], cols[6],
        ];
        let (pkg_source, tenant_mask) = parse_attrs(&cols[7..])?;
        if identities.len() == MAX_CANDIDATES {
            return Err("too many packages".into());
        }
        if identities.contains(&(pkg_source, name, version)) {
            return Err(format!("duplicate package {pkg_source}/{name} {version}"));
        }
        identities.push((pkg_source, name, version));
        let carrier = match kind {
            "elf" => Carrier::Elf,
            "wasm" => Carrier::Wasm,
            _ => return Err(format!("unknown carrier {kind}")),
        };
        let meta = metadata(
            pkg_source,
            name,
            version,
            carrier,
            provides,
            deps,
            caps_field,
            tenant_mask,
        )?;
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
    image.extend_from_slice(&0u64.to_le_bytes());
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
    let initial_sel = catalog
        .parse_graph_for_ws(graph, 0)
        .map_err(|err| format!("invalid initial graph: {err:?}"))?;
    image[INITIAL_OFF..HEADER_LEN].copy_from_slice(&initial_sel.to_u64().to_le_bytes());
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
        let src = format!(
            "{HEADER}\ntool 2 wasm alt - - file\ntool 1 wasm old - - file\nother 1 wasm - old - file"
        );
        let graph = b"# initial graph\r\n\n  tool\t1\r\nother 1\n";
        let image = build(&src, graph, |_| Ok(WASM.to_vec())).unwrap();
        let c = Catalog::parse(&image).unwrap();
        let expected_init = ActiveSelection::from_pairs([(1, 1), (2, 1)]).unwrap();
        assert_eq!(c.initial_selection(), expected_init);
        assert_eq!(c.parse_graph_for_ws(graph, 0), Ok(expected_init));
        assert_eq!(
            c.find_active_path("tool", c.initial_selection(), 0)
                .unwrap()
                .0,
            1
        );
        let alternate = c.parse_graph_for_ws(b"tool 2", 0).unwrap();
        assert_eq!(c.find_active_path("tool", alternate, 0).unwrap().0, 0);
        assert_eq!(c.stable_name_id(OFFICIAL_SOURCE, "tool"), Some(1));
        assert_eq!(c.stable_name_id(OFFICIAL_SOURCE, "other"), Some(3));
        assert!(c.find_active_path("tool", ActiveSelection::EMPTY, 0).is_none());
        assert_eq!(
            c.parse_graph_for_ws(b"\r\n  # only comment", 0),
            Ok(ActiveSelection::EMPTY)
        );
        assert_eq!(c.parse_graph_for_ws(b"tool 9", 0), Err(Error::NotFound));
        for bad in [
            &b"tool 1\ntool 2"[..],
            b"tool 1\ntool 1",
            b"tool",
            b"tool 1 @0",
            b"tool 1 @16",
            b"tool 1 @01",
            b"tool 1 extra",
            b"tool 1 @2 extra",
            b"\xff",
        ] {
            assert_eq!(c.parse_graph_for_ws(bad, 0), Err(Error::InvalidArg));
        }
        let dup_same_realm = ActiveSelection::from_pairs([(0, 1), (1, 1)]).unwrap();
        assert_eq!(c.validate_selection(dup_same_realm, 0), Err(Error::InvalidArg));
        let oob_slot = ActiveSelection::from_pairs([(3, 1)]).unwrap();
        assert_eq!(c.validate_selection(oob_slot, 0), Err(Error::InvalidArg));
        // Non-canonical u64 (hole in lane 0) must be rejected.
        assert_eq!(
            c.validate_selection(ActiveSelection::from_u64(0x0101u64 << 16), 0),
            Err(Error::InvalidArg)
        );

        let prior_revision = c.get(1).unwrap().revision;
        let reordered = format!(
            "{HEADER}\ntool 1 wasm old - - file\nother 1 wasm - old - file\ntool 2 wasm alt - - file"
        );
        let swapped = build(&reordered, b"tool 2", |_| Ok(WASM.to_vec())).unwrap();
        let updated = Catalog::parse(&swapped).unwrap();
        assert_eq!(
            updated.initial_selection(),
            ActiveSelection::from_pairs([(2, 1)]).unwrap()
        );
        assert_eq!(updated.get(0).unwrap().revision, prior_revision);
        assert!(build(&src, b"tool 1\ntool 2", |_| Ok(WASM.to_vec())).is_err());

        let mut invalid = image;
        invalid[INITIAL_OFF..HEADER_LEN]
            .copy_from_slice(&dup_same_realm.to_u64().to_le_bytes());
        assert!(Catalog::parse(&invalid).is_none());
    }

    #[test]
    fn saved_selection_matches_revisions_and_realms_across_catalog_rebuilds() {
        let other = "provider 2 wasm prod - - b.wasm";
        let original = compile(&format!("{ROW}\n{other}")).unwrap();
        let c0 = Catalog::parse(&original).unwrap();
        let rev_r1 = c0.revision_for_realm(0, 1).unwrap();
        let rev_r2 = c0.revision_for_realm(0, 2).unwrap();
        let rev_other_r3 = c0.revision_for_realm(1, 3).unwrap();
        assert_eq!(rev_r1, c0.get(0).unwrap().revision);
        assert_ne!(rev_r1, rev_r2);

        let reordered = compile(&format!("{other}\n{ROW}")).unwrap();
        let catalog = Catalog::parse(&reordered).unwrap();
        assert_eq!(
            catalog.selection_from_revisions([&rev_r1].into_iter(), 0),
            Ok(ActiveSelection::from_pairs([(1, 1)]).unwrap())
        );
        assert_eq!(
            catalog.selection_from_revisions([&rev_other_r3, &rev_r2].into_iter(), 0),
            Ok(ActiveSelection::from_pairs([(1, 2), (0, 3)]).unwrap())
        );
        assert_eq!(
            catalog.selection_from_revisions([].into_iter(), 0),
            Ok(ActiveSelection::EMPTY)
        );
        assert_eq!(
            catalog.selection_from_revisions([&rev_r1, &rev_r1].into_iter(), 0),
            Err(Error::InvalidArg)
        );

        let changed = compile(&ROW.replace("fs_read", "fs_write")).unwrap();
        let catalog = Catalog::parse(&changed).unwrap();
        assert_eq!(
            catalog.selection_from_revisions([&rev_r1].into_iter(), 0),
            Err(Error::NotFound)
        );
    }

    #[test]
    fn multi_version_realms_canonical_export_and_path_resolution() {
        let rows = "\
sum 1.0 wasm sum cnt - a.wasm
count 1.0 elf cnt vfs fs_read b.wasm
sum 2.0 wasm sum cnt - c.wasm
sum 2.0 wasm sum cnt - d.wasm source=community tenants=all";
        let image = compile(&rows.replace(" elf ", " wasm ")).unwrap();
        let c = Catalog::parse(&image).unwrap();
        assert!(c.verify());

        // Distinct stable_name_id between official/sum and community/sum.
        assert_eq!(c.stable_name_id(OFFICIAL_SOURCE, "sum"), Some(1));
        assert_eq!(c.stable_name_id("community", "sum"), Some(4));

        // Coexist three versions/sources of `sum` across realms @1, @2, @3 alongside `count` in @1.
        let graph = b"community/sum 2.0 @3\nsum 1.0 @2\nsum 2.0\ncount 1.0\n";
        let sel = c.parse_graph_for_ws(graph, 0).unwrap();
        assert_eq!(sel.len(), 4);
        // Canonical ordering: (1,1)=count, (1,2)=sum 2.0, (2,0)=sum 1.0 @2, (3,3)=community/sum 2.0 @3.
        let pairs: Vec<_> = sel.iter().collect();
        assert_eq!(pairs, vec![(1, 1), (2, 1), (0, 2), (3, 3)]);

        // Path resolution for all 4 mounts.
        assert_eq!(c.find_active_path("count", sel, 0).unwrap().0, 1);
        assert_eq!(c.find_active_path("sum", sel, 0).unwrap().0, 2);
        assert_eq!(c.find_active_path("@2/sum", sel, 0).unwrap().0, 0);
        assert_eq!(c.find_active_path("@3/community/sum", sel, 0).unwrap().0, 3);
        // @1 mount path and official/ prefix in /pkg are rejected to keep single canonical paths.
        assert!(c.find_active_path("@1/sum", sel, 0).is_none());
        assert!(c.find_active_path("official/sum", sel, 0).is_none());
        assert!(c.find_active_path("community/sum", sel, 0).is_none());

        // Export snapshot and verify deterministic canonical lines + round-trip identity.
        let mut buf = [0u8; 256];
        let n = c.format_selection(sel, 0, &mut buf).unwrap();
        let exported = core::str::from_utf8(&buf[..n]).unwrap();
        assert_eq!(
            exported,
            "count 1.0\nsum 2.0\nsum 1.0 @2\ncommunity/sum 2.0 @3\n"
        );
        assert_eq!(c.parse_graph_for_ws(&buf[..n], 0), Ok(sel));

        // Buffer too small -> Error::NoSpace.
        let mut tiny = [0u8; 8];
        assert_eq!(c.format_selection(sel, 0, &mut tiny), Err(Error::NoSpace));
    }

    #[test]
    fn official_source_priority_and_tenant_anti_enumeration() {
        let rows = "\
sum 1.0 wasm sum - - a.wasm
alt 1.0 wasm alt - - b.wasm source=community
vault-a 1.0 wasm va - safe_access c.wasm tenants=ws:0
vault-b 1.0 wasm vb - safe_access d.wasm tenants=ws:1
shared 1.0 wasm sh - - e.wasm tenants=ws:0,ws:1";
        let image = compile(rows).unwrap();
        let c = Catalog::parse(&image).unwrap();
        assert!(c.verify());

        // Official source priority: unqualified `alt 1.0` NEVER resolves to community/alt!
        assert_eq!(c.parse_graph_for_ws(b"alt 1.0", 0), Err(Error::NotFound));
        assert_eq!(
            c.parse_graph_for_ws(b"nonexistent 1.0", 0),
            Err(Error::NotFound)
        );
        let community_sel = c.parse_graph_for_ws(b"community/alt 1.0", 0).unwrap();
        assert_eq!(
            c.find_active_path("community/alt", community_sel, 0).unwrap().0,
            1
        );
        assert!(c.find_active_path("alt", community_sel, 0).is_none());
        assert_eq!(c.find_visible_name_id("alt", 0), None);
        assert_eq!(c.find_visible_name_id("community/alt", 0), Some(2));

        // Tenant isolation & anti-enumeration: ws 0 sees vault-a (not vault-b); ws 1 sees vault-b (not vault-a).
        assert!(c.get(2).unwrap().visible_to(0));
        assert!(!c.get(2).unwrap().visible_to(1));
        assert!(!c.get(3).unwrap().visible_to(0));
        assert!(c.get(3).unwrap().visible_to(1));
        assert!(c.get(4).unwrap().visible_to(0) && c.get(4).unwrap().visible_to(1));
        assert!(!c.get(4).unwrap().visible_to(2));

        assert!(c.parse_graph_for_ws(b"vault-a 1.0", 0).is_ok());
        assert_eq!(
            c.parse_graph_for_ws(b"vault-b 1.0", 0),
            Err(Error::NotFound)
        );
        assert_eq!(
            c.parse_graph_for_ws(b"vault-a 1.0", 1),
            Err(Error::NotFound)
        );
        assert!(c.parse_graph_for_ws(b"vault-b 1.0", 1).is_ok());
        assert_eq!(c.find_visible_name_id("vault-a", 0), Some(3));
        assert_eq!(c.find_visible_name_id("vault-b", 0), None);
        assert_eq!(c.find_visible_name_id("vault-b", 1), Some(4));
        assert_eq!(c.find_visible_name_id("vault-a", 1), None);

        // Revision restoration rejects cross-tenant revisions with NotFound.
        let rev_b = c.revision_for_realm(3, 1).unwrap();
        assert_eq!(
            c.selection_from_revisions([&rev_b].into_iter(), 0),
            Err(Error::NotFound)
        );
        assert!(c.selection_from_revisions([&rev_b].into_iter(), 1).is_ok());

        // Changing source or tenant_mask changes the revision digest.
        let r_base = Catalog::parse(&compile(ROW).unwrap())
            .unwrap()
            .get(0)
            .unwrap()
            .revision;
        let r_src = Catalog::parse(&compile(&format!("{ROW} source=community")).unwrap())
            .unwrap()
            .get(0)
            .unwrap()
            .revision;
        let r_ten = Catalog::parse(&compile(&format!("{ROW} tenants=ws:0")).unwrap())
            .unwrap()
            .get(0)
            .unwrap()
            .revision;
        assert_ne!(r_base, r_src);
        assert_ne!(r_base, r_ten);
        assert_ne!(r_src, r_ten);
    }

    #[test]
    fn slot_31_and_four_active_packages_do_not_grow_catalog_storage() {
        let mut rows = (0..MAX_CANDIDATES)
            .map(|i| format!("n{i} 1 wasm - - - f"))
            .collect::<Vec<_>>()
            .join("\n");
        let image = compile(&rows).unwrap();
        let c = Catalog::parse(&image).unwrap();
        let sel = c
            .parse_graph_for_ws(b"n31 1\nn30 1\nn29 1\nn28 1", 0)
            .unwrap();
        assert_eq!(
            sel,
            ActiveSelection::from_pairs([(28, 1), (29, 1), (30, 1), (31, 1)]).unwrap()
        );
        assert_eq!(
            c.parse_graph_for_ws(b"n31 1\nn30 1\nn29 1\nn28 1\nn0 1", 0),
            Err(Error::NoSpace)
        );
        let just_31 = ActiveSelection::from_pairs([(31, 1)]).unwrap();
        assert_eq!(c.find_active_path("n31", just_31, 0).unwrap().0, 31);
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
        let (i, consumer) = c.find_version(OFFICIAL_SOURCE, "consumer", "1.0").unwrap();
        let provider = c.get(1).unwrap();
        assert_eq!(i, 0);
        assert!(c.get(2).is_none() && c.find_version(OFFICIAL_SOURCE, "missing", "1").is_none());
        assert_eq!(consumer.image, WASM);
        assert_eq!(consumer.image.as_ptr(), provider.image.as_ptr());
        assert_eq!(consumer.digest, *lore_store::chunk_address(WASM).as_bytes());
        assert_ne!(consumer.revision, provider.revision);
        assert_eq!((consumer.version, provider.version), ("1.0", "2"));
        assert_eq!(consumer.source, OFFICIAL_SOURCE);
        assert_eq!(consumer.tenant_mask, u32::MAX);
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
            "@2 1 wasm - - - mod",
            ". 1 wasm - - - mod",
            "x 1 wasm tag,tag - - mod",
            "x 1 wasm - toolong - mod",
            "x 1 wasm - a,b,c,d,e - mod",
            "x 1 wasm - - root mod",
            "x 1 elf - - - wasm",
            "x 1 flat - - - mod",
            "x 1 wasm - - - mod\nx 1 wasm - - - mod",
            "x 1 wasm - - - mod source=bad/src",
            "x 1 wasm - - - mod tenants=ws:32",
            "x 1 wasm - - - mod tenants=bad",
            "x 1 wasm - - - mod unknown=1",
            "x 1 wasm - - - mod source=a source=b",
            "x 1 wasm - - - mod tenants=all tenants=ws:0",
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
