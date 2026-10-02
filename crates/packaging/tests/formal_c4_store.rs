//! Observe the C4 normal raw-store slice from a signed full-disk image.
//!
//! This ignored harness only reads its input. It mounts the normal namespace with the original
//! raw-store verifier and writes an exclusive JSON evidence file (plus the exact preparation
//! record when a domain-4 Head exists).
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use shared::bootstrap_preparation::{self, PreparationRecord, MAX_BYTES};
use shared::raw_store::{
    RawStoreGeometry, RawStoreSegmentPageLedger, RawStoreTransactionPageView,
    RAW_STORE_ARENA_OFFSET, RAW_STORE_SEGMENT_BYTES,
};

#[path = "support/raw_store_mount.rs"]
mod raw_store_mount;
#[path = "support/raw_store_observe.rs"]
mod raw_store_observe;
#[path = "support/raw_store_write.rs"]
mod raw_store_write;

const INPUT_ENV: &str = "SCRIPTOS_C4_STORE_INPUT";
const OUTPUT_ENV: &str = "SCRIPTOS_C4_STORE_OUTPUT";

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            character if character <= '\u{1f}' => {
                out.push_str(&format!("\\u{:04x}", character as u32));
            }
            character => out.push(character),
        }
    }
    out.push('"');
    out
}

fn required_path(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("set {name}")))
}

fn write_new(path: &Path, bytes: &[u8]) {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .unwrap_or_else(|error| panic!("create {} exclusively: {error}", path.display()));
    file.write_all(bytes).unwrap();
    file.sync_all().unwrap();
}

#[test]
#[ignore = "requires SCRIPTOS_C4_STORE_INPUT full signed .raw and SCRIPTOS_C4_STORE_OUTPUT new JSON path"]
fn observe_signed_c4_normal_store() {
    let input_path = required_path(INPUT_ENV);
    let output_path = required_path(OUTPUT_ENV);
    assert!(output_path
        .extension()
        .is_some_and(|extension| extension == "json"));

    let full_disk = fs::read(&input_path).unwrap();
    let full_disk_blake3 = blake3::hash(&full_disk).to_hex().to_string();
    let manifest = packaging::qemu_virt_m1_c3::manifest();
    let logical_block_bytes = usize::try_from(manifest.logical_block_bytes()).unwrap();
    let start = usize::try_from(
        manifest
            .normal_block_namespace_start_lba()
            .checked_mul(manifest.logical_block_bytes() as u64)
            .unwrap(),
    )
    .unwrap();
    assert!(
        start < full_disk.len(),
        "normal namespace starts past disk end"
    );
    assert_eq!(start % logical_block_bytes, 0);
    let normal = &full_disk[start..];
    assert_eq!(normal.len() % logical_block_bytes, 0);

    let geometry = RawStoreGeometry::from_blocks(
        u64::try_from(normal.len() / logical_block_bytes).unwrap(),
        manifest.logical_block_bytes(),
    )
    .unwrap();
    let segment_count = usize::try_from(
        (geometry.maximum_committed_capacity_bytes() - RAW_STORE_ARENA_OFFSET)
            / RAW_STORE_SEGMENT_BYTES,
    )
    .unwrap();
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; segment_count];
    let mounted = raw_store_mount::mount(normal, &mut ledger).unwrap();
    let anchor = mounted.anchor();
    let binding = manifest.bootstrap_catalog_binding();
    assert_eq!(anchor.logical_block_bytes, manifest.logical_block_bytes());
    assert_eq!(anchor.store_id, binding.store_id());

    let transaction_page =
        raw_store_mount::read_page(normal, anchor.last_transaction_offset).unwrap();
    let transaction =
        RawStoreTransactionPageView::parse(&transaction_page, anchor.committed_capacity_bytes)
            .unwrap();
    assert_eq!(transaction.page_digest(), anchor.last_transaction_digest);
    assert_eq!(
        transaction.proposed_anchor_generation(),
        anchor.anchor_generation
    );
    assert_eq!(transaction.proposed_session_state(), anchor.session_state);
    assert_eq!(
        transaction.proposed_session_sequence(),
        anchor.session_sequence
    );
    assert_eq!(
        transaction.proposed_unclean_recovery_count(),
        anchor.unclean_recovery_count
    );

    let package_domain = shared::system_boot::PACKAGE_RAW_STORE_DOMAIN;
    let catalog_bytes =
        raw_store_observe::claimed_bytes(normal, &mounted, package_domain, binding.object_id());
    let catalog = shared::bootstrap_catalog::Catalog::parse(&catalog_bytes).unwrap();
    assert_eq!(catalog.commitment(), binding.commitment());

    let preparation_domain = shared::system_boot::ASSEMBLER_RAW_STORE_DOMAIN;
    let head = raw_store_write::lookup_ref(
        normal,
        &mounted,
        preparation_domain.raw(),
        bootstrap_preparation::head_key(),
    );
    let mut preparation_json = String::from("null");
    let mut preparation_file = None;
    if let Some(head) = head {
        let record_bytes = raw_store_observe::claimed_bytes(
            normal,
            &mounted,
            preparation_domain,
            head.object_id(),
        );
        assert!(record_bytes.len() <= MAX_BYTES);
        let record = PreparationRecord::parse(&record_bytes).unwrap();
        assert_eq!(
            record.binding(),
            binding,
            "Head selector binding differs from signed machine manifest"
        );
        assert_eq!(record.raw_object_id(), head.object_id());
        assert_eq!(
            raw_store_write::lookup_ref(
                normal,
                &mounted,
                preparation_domain.claim_tree_domain_raw(),
                head.object_id(),
            )
            .unwrap()
            .object_id(),
            head.object_id()
        );
        // PreparationRecord::parse validates the original v1 schema, including workspace count=1.
        assert_eq!(
            u32::from_le_bytes(record.as_bytes()[120..124].try_into().unwrap()),
            1
        );
        let forest = record.catalog().forest();
        preparation_json = format!(
            "{{\"head_object_id\":\"{}\",\"head_ref_sequence\":{},\"record_bytes\":{},\"record_blake3\":\"{}\",\"selector_binding_store_id\":\"{}\",\"selector_binding_object_id\":\"{}\",\"selector_binding_commitment\":\"{}\",\"action_count\":{},\"nodes\":{},\"normal_workspace_count\":1}}",
            hex(&head.object_id()),
            head.ref_sequence(),
            record_bytes.len(),
            blake3::hash(&record_bytes).to_hex(),
            hex(&record.binding().store_id()),
            hex(&record.binding().object_id()),
            hex(&record.binding().commitment()),
            record.catalog().action_count(),
            forest.node_count(),
        );
        let sibling = output_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("preparation.bin");
        write_new(&sibling, &record_bytes);
        preparation_file = Some(sibling.file_name().unwrap().to_string_lossy().into_owned());
    }

    // This observer targets the C4 empty-Identity-store checkpoint after assembler readiness.
    // The source lookup has already completed through the original raw ref verifier; absence is
    // distinct from any mount, lookup, claim, or transport failure (all of which fail above).
    let identity_domain = shared::system_boot::IDENTITY_RAW_STORE_DOMAIN;
    let identity_ref_key = shared::identity_creation::head_ref_key();
    let identity_head =
        raw_store_write::lookup_ref(normal, &mounted, identity_domain.raw(), identity_ref_key);
    assert!(
        identity_head.is_none(),
        "this C4 empty-store observer expects verified Identity Head absence"
    );
    let mut identity_history = scriptos_system_services::identity_recovery::RecoveredHistory::new();
    let identity_summary = identity_history
        .recover(
            anchor.store_id,
            Ok::<_, &'static str>(None),
            shared::system_boot::IDENTITY_MAX_HISTORY_RECORDS,
            |_object_id, _output| Err("unexpected object read when verified Head is absent"),
        )
        .expect("original Identity recovery must accept only verified Head absence");
    assert_eq!(identity_summary.latest, None);
    assert_eq!(identity_summary.created_users, 0);

    let output = format!(
        "{{\n  \"schema\":\"scriptos.formal-c4-store-observation.v2\",\n  \"input\":{{\"path\":{},\"full_disk_bytes\":{},\"full_disk_blake3\":\"{}\",\"normal_start_lba\":{},\"normal_start_bytes\":{},\"normal_bytes\":{}}},\n  \"store\":{{\"store_id\":\"{}\",\"anchor_generation\":{},\"session_state\":\"{:?}\",\"session_sequence\":{},\"clean_session_sequence\":{},\"unclean_recovery_count\":{},\"last_transaction\":{{\"operation\":\"{:?}\",\"operation_id\":{},\"page_digest\":\"{}\"}},\"committed_capacity_bytes\":{},\"object_root\":{{\"offset\":{},\"digest\":\"{}\"}},\"ref_root\":{{\"offset\":{},\"digest\":\"{}\"}}}},\n  \"bootstrap_catalog\":{{\"object_id\":\"{}\",\"commitment\":\"{}\",\"action_count\":{},\"nodes\":{}}},\n  \"domain4_preparation\":{},\n  \"domain2_identity\":{{\"head_ref_key\":\"{}\",\"verified_head_absent\":true,\"history_record_count\":0,\"created_user_count\":{},\"recovered_user_count\":0}},\n  \"preparation_file\":{}\n}}\n",
        json_string(&input_path.display().to_string()),
        full_disk.len(),
        full_disk_blake3,
        manifest.normal_block_namespace_start_lba(),
        start,
        normal.len(),
        hex(&anchor.store_id),
        anchor.anchor_generation,
        anchor.session_state,
        anchor.session_sequence,
        anchor.clean_session_sequence,
        anchor.unclean_recovery_count,
        transaction.operation(),
        transaction.operation_id(),
        hex(&transaction.page_digest()),
        anchor.committed_capacity_bytes,
        anchor.object_root_offset,
        hex(&anchor.object_root_digest),
        anchor.ref_root_offset,
        hex(&anchor.ref_root_digest),
        hex(&binding.object_id()),
        hex(&binding.commitment()),
        catalog.action_count(),
        catalog.forest().node_count(),
        preparation_json,
        hex(&identity_ref_key),
        identity_summary.created_users,
        preparation_file
            .map(|name| format!("\"{name}\""))
            .unwrap_or_else(|| "null".to_owned()),
    );
    write_new(&output_path, output.as_bytes());
}
