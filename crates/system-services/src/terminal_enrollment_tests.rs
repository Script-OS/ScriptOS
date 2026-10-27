//! Real Native wire and lifecycle call script; the host arena simulates kernel/HS effects only.
extern crate std;
use super::*;
use runtime_native::memory::AnonymousMemory;
use shared::credential_service as wire;
use shared::kernel_abi::*;
use shared::memory_service::{MmAnonymousPageRange, MmAnonymousReservationSpec,
    MmSystemMemoryReply as Reply, MmSystemMemoryRequest as Request, MmSystemMemoryRequestId};
use std::{alloc::{alloc, dealloc, Layout}, vec::Vec};

fn handle(slot: u32, generation: u32, kind: HandleType) -> RawHandle {
    RawHandle::new(slot, generation, kind).unwrap()
}
fn envelope(status: u32, words: [u64; 2]) -> InvocationResultEnvelope {
    InvocationResultEnvelope { transport_status: KernelStatus::Success, provider_status: status,
        delivery_status: KernelStatus::Success, result_attachment_count: 0, delivered_attachment_count: 0,
        inline_words: words, attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize] }
}

#[test]
fn enrollment_moves_actual_secret_wire_and_cleans_only_the_typed_terminal() {
    let handles = initial_handles();
    let mm = handle(5, 1, HandleType::Endpoint);
    let credential = handle(6, 1, HandleType::Endpoint);
    let snapshot = handle(20, 1, HandleType::Buffer);
    let mm_invocation = handle(21, 1, HandleType::Invocation);
    let invocation = handle(22, 1, HandleType::Invocation);
    let profile_key = BulkBufferProfileKey::new(1).unwrap();
    let mut memory = AnonymousMemory::new(handles[0], handles[2], mm, 0, 1000, 1000).unwrap();
    memory.set_outer_deadline(Some(AbsoluteDeadline::new(10_000, 1))).unwrap();
    let layout = Layout::from_size_align(4096, 4096).unwrap();
    let page = unsafe { alloc(layout) };
    assert!(!page.is_null());
    let mut control = [0xa5; 4096];
    let control_ptr = control.as_mut_ptr();
    let mut ids = Vec::new();
    for attempt in 0..3 {
        let reservation = VirtualLayoutReservationId::new(1, attempt + 1).unwrap();
        let buffer = handle(30, attempt + 1, HandleType::Buffer);
        let range = MmAnonymousPageRange::new(0, 1).unwrap();
        let mut input = [0; wire::MAX_INPUT_BYTES];
        let length = wire::Input { login_name: "alice", display_name: Some("Alice"),
            password: "a private UTF-8 密码 phrase" }.encode(&mut input).unwrap();
        let mut phase = 0;
        let mut active = None;
        let mut descriptor = Vec::new();
        let mut moved = false;
        let mut terminal_closed = false;
        unsafe { core::ptr::write_bytes(page, 0xa5, 4096) };
        let mut execute = |call: TrapCall| {
            let request = decode_request(call.call() as u64, call.words()).unwrap();
            let words = match request {
                DecodedKernelRequest::WaitControl(_) => [0, 1, pack_wait_observation(0, INVOCATION_TERMINAL)],
                DecodedKernelRequest::CapInvoke(cap) if cap.target == handles[2] => [100, 1, 100],
                DecodedKernelRequest::CapInvoke(cap) if cap.target == handles[0] => {
                    assert_eq!(cap.control.operation(), PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER);
                    assert_eq!(cap.inline_words[0], control_ptr as u64, "only Ordinary public scratch is snapshotted");
                    descriptor = unsafe { core::slice::from_raw_parts(control_ptr, cap.inline_words[1] as usize).to_vec() };
                    [snapshot.raw(), cap.inline_words[1], 0]
                }
                DecodedKernelRequest::CapInvoke(cap) if cap.target == mm => {
                    let request = MmSystemMemoryRequestId::new(cap.inline_words[0]).unwrap();
                    let expected = match phase {
                        0 => Request::ReserveAnonymous { request, spec: MmAnonymousReservationSpec::new(1, 12).unwrap() },
                        1 => Request::CommitAnonymous { request, reservation, range },
                        2 => Request::AcquireBulkBufferWindow { request, profile_key },
                        3 => Request::DecommitAnonymous { request, reservation, range },
                        4 => Request::ReleaseAnonymous { request, reservation },
                        _ => panic!("unexpected higher request"),
                    };
                    let descriptor_handle = if let Some(bytes) = expected.encode_buffer_descriptor() {
                        assert_eq!(descriptor, bytes);
                        assert!(unsafe { core::slice::from_raw_parts(control_ptr, 4096) }.iter().all(|b| *b == 0));
                        snapshot
                    } else { RawHandle::INVALID };
                    assert_eq!(call, TrapCall::mm_system_memory_invoke_start(mm, expected, descriptor_handle, cap.deadline).unwrap());
                    if phase == 3 {
                        assert!(moved && terminal_closed);
                        assert!(unsafe { core::slice::from_raw_parts(page, 4096) }.iter().all(|b| *b == 0xe0 + attempt as u8),
                            "user consumer never re-accesses or erases the revoked source");
                    }
                    ids.push(request.raw());
                    active = Some(expected);
                    [mm_invocation.raw(), 0, 0]
                }
                DecodedKernelRequest::CapInvoke(cap) if cap.target == credential => {
                    assert_eq!(phase, 3);
                    let expected = wire::EnrollFirst { creation_operation: [0x55; 32], normal_workspace: 9,
                        normal_generation: 2, payload_bytes: length as u64, secret: buffer };
                    assert_eq!(descriptor, expected.encode_descriptor(cap.deadline).unwrap());
                    let header = InvocationDescriptorHeader::from_le_bytes(descriptor[..InvocationDescriptorHeader::BYTE_LEN].try_into().unwrap());
                    let attachment = HandleAttachment::from_le_bytes(descriptor[header.attachments_offset as usize..].try_into().unwrap());
                    assert_eq!(attachment.handle, buffer);
                    assert_eq!(attachment.transfer_mode, TransferMode::Move as u8);
                    assert_eq!(attachment.rights, BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE);
                    assert_eq!((attachment.operation_budget_ceiling, attachment.delegation_depth), (1, 0));
                    assert_eq!(call, TrapCall::endpoint_invoke_start(credential, wire::ENROLL_FIRST,
                        1, [length as u64, 0], snapshot, 1, cap.deadline).unwrap());
                    {
                        let bytes = unsafe { core::slice::from_raw_parts(page, 4096) };
                        let decoded = wire::Input::parse(&bytes[..length]).unwrap();
                        assert_eq!(decoded.login_name, "alice");
                        assert_eq!(decoded.display_name, Some("Alice"));
                        assert_eq!(decoded.password, "a private UTF-8 密码 phrase");
                        assert!(bytes[length..].iter().all(|b| *b == 0));
                    }
                    assert!(unsafe { core::slice::from_raw_parts(control_ptr, 4096) }.iter().all(|b| *b == 0));
                    // Simulate the original Move consuming the source PTE. Only original HS
                    // Decommit below may scrub this backing; no user access is permitted now.
                    unsafe { core::ptr::write_bytes(page, 0xe0 + attempt as u8, 4096) };
                    moved = true;
                    [invocation.raw(), 0, 0]
                }
                DecodedKernelRequest::CapInvoke(cap) if cap.control.operation() == META_OPERATION_CLOSE => {
                    assert_ne!(cap.target, buffer, "Move consumed the source handle; never Close it");
                    if cap.target == invocation { terminal_closed = true; }
                    [0; 3]
                }
                DecodedKernelRequest::CapInvoke(cap) if cap.control.operation() == INVOCATION_OPERATION_TAKE_RESULT => {
                    let result = if cap.target == invocation {
                        match attempt {
                            0 => envelope(wire::Status::Success as u32, [7, 2]),
                            1 => envelope(wire::Status::Rejected as u32, [0, 0]),
                            2 => InvocationResultEnvelope { transport_status: KernelStatus::ProviderDead, ..envelope(0, [0, 0]) },
                            _ => unreachable!(),
                        }
                    } else {
                        assert_eq!(cap.target, mm_invocation);
                        let reply = match active.unwrap() {
                            Request::ReserveAnonymous { .. } => Reply::Reserved { reservation, gva: page as u64 },
                            Request::CommitAnonymous { .. } => Reply::Committed { reservation },
                            Request::AcquireBulkBufferWindow { .. } => Reply::BulkBufferWindow { buffer, gva: page as u64, length: 4096 },
                            Request::DecommitAnonymous { .. } => {
                                unsafe { core::ptr::write_bytes(page, 0, 4096) }; // exact original HS scrub success
                                Reply::Decommitted { reservation }
                            }
                            Request::ReleaseAnonymous { .. } => Reply::Released { reservation },
                            _ => unreachable!(),
                        };
                        let mut result = envelope(reply.provider_status() as u32, reply.inline_words());
                        if let Reply::BulkBufferWindow { buffer, .. } = reply {
                            result.result_attachment_count = 1;
                            result.delivered_attachment_count = 1;
                            result.attachments[0] = buffer;
                        }
                        phase += 1;
                        result
                    };
                    let out = unsafe { core::slice::from_raw_parts_mut(cap.inline_words[0] as *mut u8, cap.inline_words[1] as usize) };
                    [result.encode(out).unwrap() as u64, 0, 0]
                }
                other => panic!("unexpected enrollment call or password echo: {other:?}"),
            };
            Ok(KernelCallSuccess { words })
        };
        let result = unsafe { submit_enrollment(&mut memory, credential, profile_key, 9, 2, [0x55; 32],
            &mut input[..length], &mut control, &mut execute) };
        drop(execute);
        assert!(input.iter().all(|b| *b == 0));
        match attempt {
            0 => assert_eq!(result, Ok((wire::Status::Success, [7, 2]))),
            1 => assert_eq!(result, Ok((wire::Status::Rejected, [0, 0]))),
            2 => {
                assert_eq!(result, Err(EnrollmentError::Wire(wire::Error::Transport(KernelStatus::ProviderDead))));
                assert_eq!(phase, 3, "unknown custody cannot submit Decommit or Release");
                assert!(unsafe { core::slice::from_raw_parts(page, 4096) }.iter().all(|b| *b == 0xe2));
            }
            _ => unreachable!(),
        }
        assert!(control.iter().all(|b| *b == 0));
    }
    assert_eq!(ids, (1..=13).collect::<Vec<_>>());
    // No further request is started after unknown; retain this client for process teardown.
    assert_eq!(memory.next_request_id().unwrap().raw(), 14);
    unsafe { core::ptr::write_bytes(page, 0, 4096); dealloc(page, layout); }
}
