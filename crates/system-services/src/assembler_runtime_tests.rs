extern crate std;
use super::*;
use shared::bootstrap_catalog::CatalogBinding;
use shared::kernel_abi::*;
use shared::memory_service::{
    MmSystemMemoryProviderStatus, MmSystemMemoryReply, MmSystemMemoryRequest,
    MmSystemMemoryRequestId,
};
use shared::startup_abi::{
    StartupDataView, STARTUP_ABI_REVISION, STARTUP_ARG_RECORD_BYTES,
    STARTUP_DATA_FLAG_NO_ENVIRONMENT, STARTUP_DATA_HEADER_BYTES, STARTUP_DATA_MAGIC,
    STARTUP_PROVENANCE_TRUST_HEADER_BYTES, STARTUP_PROVENANCE_TRUST_KEY_BYTES,
    STARTUP_PROVISIONING_KIND_ASSEMBLER, STARTUP_PROVISIONING_KIND_PACKAGE,
};
use std::vec::Vec;

fn handle(slot: u32, kind: HandleType) -> RawHandle {
    RawHandle::new(slot, 1, kind).unwrap()
}

fn catalog_buffer() -> RawHandle {
    handle(30, HandleType::Buffer)
}
fn raw_buffer() -> RawHandle {
    handle(31, HandleType::Buffer)
}
fn invocation() -> RawHandle {
    handle(32, HandleType::Invocation)
}

fn mm_script(
    replies: &[(u64, MmSystemMemoryReply)],
    close_failure: bool,
) -> (Result<[RawHandle; 2], KernelCallError>, Vec<&'static str>) {
    let mut completed = 0;
    let mut events = Vec::new();
    let mut deadlines = [None, None];
    let initial = assembler_initial_handles();
    let result = acquire_with(0x1000, 0x3000, &mut |call| match decode_request(
        call.call() as u64,
        call.words(),
    )
    .unwrap()
    {
        DecodedKernelRequest::CurrentExecution(CurrentExecutionRequest::Yield) => {
            events.push("yield");
            Ok(KernelCallSuccess { words: [0; 3] })
        }
        DecodedKernelRequest::WaitControl(wait) => {
            events.push("wait");
            assert_eq!(
                wait.arguments,
                WaitArguments::One {
                    target: invocation(),
                    interests: INVOCATION_TERMINAL,
                    expected: 0
                }
            );
            Ok(KernelCallSuccess {
                words: [0, 1, pack_wait_observation(0, INVOCATION_TERMINAL)],
            })
        }
        DecodedKernelRequest::CapInvoke(cap)
            if cap.target == initial[ASSEMBLER_CLOCK_SLOT as usize] =>
        {
            events.push("clock");
            Ok(KernelCallSuccess { words: [100, 1, 0] })
        }
        DecodedKernelRequest::CapInvoke(cap)
            if cap.target == initial[ASSEMBLER_MEMORY_CLIENT_SLOT as usize] =>
        {
            let id = replies[completed].0;
            let expected = MmSystemMemoryRequest::AcquireBulkBufferWindow {
                request: MmSystemMemoryRequestId::new(id).unwrap(),
                profile_key: match id {
                    1 => ASSEMBLER_CATALOG_PROFILE_KEY,
                    _ => ASSEMBLER_RAW_PROFILE_KEY,
                },
            };
            assert_eq!(
                call,
                TrapCall::mm_system_memory_invoke_start(
                    cap.target,
                    expected,
                    RawHandle::INVALID,
                    cap.deadline
                )
                .unwrap()
            );
            let previous = deadlines[id as usize - 1].get_or_insert(cap.deadline);
            assert_eq!(*previous, cap.deadline);
            events.push("start");
            Ok(KernelCallSuccess {
                words: [invocation().raw(), 0, 0],
            })
        }
        DecodedKernelRequest::CapInvoke(cap)
            if cap.target == invocation()
                && cap.control.operation() == INVOCATION_OPERATION_TAKE_RESULT =>
        {
            let reply = replies[completed].1;
            let mut envelope = InvocationResultEnvelope {
                transport_status: KernelStatus::Success,
                provider_status: reply.provider_status() as u32,
                delivery_status: KernelStatus::Success,
                result_attachment_count: 0,
                delivered_attachment_count: 0,
                inline_words: reply.inline_words(),
                attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
            };
            if let Some(buffer) = reply.result_attachment() {
                envelope.result_attachment_count = 1;
                envelope.delivered_attachment_count = 1;
                envelope.attachments[0] = buffer;
            }
            let out = unsafe {
                core::slice::from_raw_parts_mut(
                    cap.inline_words[0] as *mut u8,
                    cap.inline_words[1] as usize,
                )
            };
            let n = envelope.encode(out).unwrap();
            completed += 1;
            events.push("take");
            Ok(KernelCallSuccess {
                words: [n as u64, 0, 0],
            })
        }
        DecodedKernelRequest::CapInvoke(cap)
            if cap.target == invocation() && cap.control.operation() == META_OPERATION_CLOSE =>
        {
            events.push("close");
            if close_failure {
                Err(KernelCallError::Kernel(KernelStatus::OperationDenied))
            } else {
                Ok(KernelCallSuccess { words: [0, 0, 0] })
            }
        }
        other => panic!("unexpected request {other:?}"),
    });
    (result, events)
}

#[test]
fn mm_pending_is_bounded_same_request_and_each_window_has_distinct_binding() {
    let pending = MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::Pending);
    let catalog = MmSystemMemoryReply::BulkBufferWindow {
        buffer: catalog_buffer(),
        gva: 0x1000,
        length: 8192,
    };
    let raw = MmSystemMemoryReply::BulkBufferWindow {
        buffer: raw_buffer(),
        gva: 0x3000,
        length: 4096,
    };
    let (result, events) = mm_script(&[(1, pending), (1, catalog), (2, raw)], false);
    assert_eq!(result, Ok([catalog_buffer(), raw_buffer()]));
    assert_eq!(events.iter().filter(|e| **e == "yield").count(), 1);
    let (result, events) = mm_script(&[(1, pending)], true);
    assert!(result.is_err());
    assert!(!events.contains(&"yield"));
    let (result, events) = mm_script(&[(1, pending); 4], false);
    assert!(result.is_err());
    assert_eq!(events.iter().filter(|e| **e == "start").count(), 4);
    for invalid in [
        MmSystemMemoryReply::BulkBufferWindow {
            buffer: catalog_buffer(),
            gva: 0x3000,
            length: 8192,
        },
        MmSystemMemoryReply::BulkBufferWindow {
            buffer: raw_buffer(),
            gva: 0x4000,
            length: 4096,
        },
        MmSystemMemoryReply::BulkBufferWindow {
            buffer: raw_buffer(),
            gva: 0x3000,
            length: 8192,
        },
    ] {
        let (result, events) = mm_script(&[(1, catalog), (2, invalid)], false);
        assert!(result.is_err());
        assert_eq!(events.last(), Some(&"close"));
    }
    assert!(acquire_with(0x1000, 0x1000, &mut |_| panic!("aliased page invoked MM")).is_err());
    assert!(acquire_with(0x1000, 0x2000, &mut |_| panic!(
        "overlapping window invoked MM"
    ))
    .is_err());
    assert!(acquire_with(0x1000, 0x2000, &mut |_| panic!(
        "aliased catalog and raw owner invoked MM"
    ))
    .is_err());
}

#[test]
fn unaligned_or_zero_owner_stops_before_any_trap() {
    let mut events = Vec::new();
    assert!(acquire_with(0, 0x2000, &mut |_| {
        events.push("trap");
        Ok(KernelCallSuccess { words: [0, 0, 0] })
    })
    .is_err());
    assert!(acquire_with(0x1001, 0x2000, &mut |_| {
        events.push("trap");
        Ok(KernelCallSuccess { words: [0, 0, 0] })
    })
    .is_err());
    assert!(acquire_with(0x1000, 0x3001, &mut |_| {
        events.push("trap");
        Ok(KernelCallSuccess { words: [0, 0, 0] })
    })
    .is_err());
    assert!(events.is_empty());
}

fn catalog_binding() -> CatalogBinding {
    CatalogBinding::new([1; 32], [2; 32], 146, [3; 32]).unwrap()
}

fn provenance_preimage() -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.resize(
        STARTUP_PROVENANCE_TRUST_HEADER_BYTES + STARTUP_PROVENANCE_TRUST_KEY_BYTES,
        0,
    );
    bytes[..8].copy_from_slice(&7u64.to_le_bytes());
    bytes[8..12].copy_from_slice(&1u32.to_le_bytes());
    bytes[16..48].fill(0x11);
    bytes[48..80].fill(0x22);
    bytes
}

fn startup(entry: shared::startup_abi::EntryContractId, kind: u32, payload: &[u8]) -> Vec<u8> {
    let total = STARTUP_DATA_HEADER_BYTES + payload.len();
    let mut bytes = Vec::new();
    bytes.resize(total, 0);
    bytes[0..8].copy_from_slice(&STARTUP_DATA_MAGIC);
    bytes[8..10].copy_from_slice(&STARTUP_ABI_REVISION.to_le_bytes());
    bytes[10..12].copy_from_slice(&(STARTUP_DATA_HEADER_BYTES as u16).to_le_bytes());
    bytes[12..16].copy_from_slice(&STARTUP_DATA_FLAG_NO_ENVIRONMENT.to_le_bytes());
    bytes[16..20].copy_from_slice(&(total as u32).to_le_bytes());
    bytes[24..26].copy_from_slice(&(STARTUP_ARG_RECORD_BYTES as u16).to_le_bytes());
    bytes[28..32].copy_from_slice(&(STARTUP_DATA_HEADER_BYTES as u32).to_le_bytes());
    bytes[32..36].copy_from_slice(&(STARTUP_DATA_HEADER_BYTES as u32).to_le_bytes());
    bytes[40..56].copy_from_slice(&entry.bytes());
    if kind != 0 {
        bytes[120..124].copy_from_slice(&kind.to_le_bytes());
        bytes[124..126].copy_from_slice(&(STARTUP_DATA_HEADER_BYTES as u16).to_le_bytes());
        bytes[126..128].copy_from_slice(&(payload.len() as u16).to_le_bytes());
        bytes[STARTUP_DATA_HEADER_BYTES..].copy_from_slice(payload);
    }
    bytes
}

#[test]
fn bootstrap_arguments_need_the_independent_system_profile_and_exact_typed_source() {
    let profile = shared::boot_policy::M1AssemblerRootBuildProfile::new(
        packaging::qemu_virt_m1_c3::m1_raw_store_root_profile(), true, 11).unwrap();
    let selection = packaging::boot_native_source::qemu_system_source_fixture().unwrap().selection();
    let with_source = profile.with_source(selection).unwrap();
    let data = |source, arguments: &[&str]| packaging::boot_root::encode_assembler_boot_provisioning_with_source(
        ASSEMBLER_ENTRY_CONTRACT_ID, catalog_binding(), source, None, arguments, &provenance_preimage()).unwrap();
    let bytes = data(Some(selection), &["caller-supplied", ""]);
    let view = StartupDataView::parse(&bytes).unwrap();
    assert_eq!(boot_selector(view, Some(with_source)).unwrap().source_selection(), Some(selection));
    assert!(boot_selector(view, Some(profile)).is_err());
    assert!(boot_selector(view, None).is_err());
    let no_source = data(None, &["x"]);
    let no_source = StartupDataView::parse(&no_source).unwrap();
    assert!(boot_selector(no_source, Some(profile)).is_err());
    let normal = shared::boot_policy::M1AssemblerRootBuildProfile::new(
        packaging::qemu_virt_m1_c3::m1_raw_store_root_profile(), false, 11).unwrap();
    assert!(boot_selector(no_source, Some(normal)).is_err());
    let empty = data(None, &[]);
    assert!(boot_selector(StartupDataView::parse(&empty).unwrap(), Some(normal)).is_ok());

    let initial = shared::startup_abi::InitialBlueprintSelectionObjectId::new([0x6d; 32]).unwrap();
    let selected = packaging::boot_root::encode_assembler_boot_provisioning_with_source(
        ASSEMBLER_ENTRY_CONTRACT_ID,
        catalog_binding(),
        Some(selection),
        Some(initial),
        &[],
        &provenance_preimage(),
    )
    .unwrap();
    let selected = boot_selector(StartupDataView::parse(&selected).unwrap(), Some(with_source));
    #[cfg(feature = "package-verification")]
    assert_eq!(selected.unwrap().initial_selection_object_id(), Some(initial));
    #[cfg(not(feature = "package-verification"))]
    assert_eq!(selected, Err(KernelStatus::WrongState));
}

#[test]
fn boot_selector_reads_assembler_kind_and_rejects_absent_or_cross_kind() {
    let binding = catalog_binding();
    let mut assembler_payload = binding.to_bytes().to_vec();
    assembler_payload.resize(shared::startup_abi::ASSEMBLER_PROVISIONING_PREFIX_BYTES, 0);
    assembler_payload.extend_from_slice(&provenance_preimage());
    let bytes = startup(
        ASSEMBLER_ENTRY_CONTRACT_ID,
        STARTUP_PROVISIONING_KIND_ASSEMBLER,
        &assembler_payload,
    );
    let selector = boot_selector(StartupDataView::parse(&bytes).unwrap(), None).unwrap();
    assert_eq!(selector.binding(), binding);
    assert_eq!(selector.binding().store_id(), binding.store_id());

    let mut package_payload = binding.to_bytes().to_vec();
    package_payload.extend_from_slice(&provenance_preimage());
    let package = startup(
        ASSEMBLER_ENTRY_CONTRACT_ID,
        STARTUP_PROVISIONING_KIND_PACKAGE,
        &package_payload,
    );
    assert_eq!(
        boot_selector(StartupDataView::parse(&package).unwrap(), None).unwrap_err(),
        KernelStatus::AbiRevisionMismatch
    );
    let absent = startup(ASSEMBLER_ENTRY_CONTRACT_ID, 0, &[]);
    assert_eq!(
        boot_selector(StartupDataView::parse(&absent).unwrap(), None).unwrap_err(),
        KernelStatus::AbiRevisionMismatch
    );
    let wrong_entry = startup(
        PACKAGE_ENTRY_CONTRACT_ID,
        STARTUP_PROVISIONING_KIND_ASSEMBLER,
        &assembler_payload,
    );
    assert_eq!(
        boot_selector(StartupDataView::parse(&wrong_entry).unwrap(), None).unwrap_err(),
        KernelStatus::AbiRevisionMismatch
    );
}
