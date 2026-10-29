//! Ordinary 16550 adapter. Physical registers stay behind its exact Device mapping;
//! the only public data plane is the two pre-created typed byte streams.

use crate::boot_invocation;
use zeroize::Zeroize;
use runtime_native::memory::{AnonymousMemory, Error as MemoryError, Progress};
use runtime_native::trap::{
    ControlBufferSnapshot, DeviceWaitResult, KernelCallError, KernelCallSuccess, TrapCall,
    WaitManyResult,
};
use shared::{
    byte_stream::{
        ByteIoOutcomeKind, ByteIoResult, BYTE_SINK_BROKEN, BYTE_SOURCE_EOF, BYTE_SOURCE_READABLE,
    },
    kernel_abi::{
        AbsoluteDeadline, DeviceMmioMapDescriptor, KernelStatus, WaitSpec,
        DEVICE_READY_INTERRUPT_PENDING, DEVICE_READY_MASK, DEVICE_READY_TERMINAL,
    },
    memory_service::{
        MmDeviceLayoutSpec, MmSystemMemoryReply, MmSystemMemoryRequest,
    },
    uart_driver::*,
};
#[cfg(test)]
use shared::kernel_abi::RawHandle;

pub trait UartRegisters {
    fn read(&mut self, offset: usize) -> u8;
    fn write(&mut self, offset: usize, value: u8);
}

const IER: usize = 1;
const IIR_FCR: usize = 2;
const LCR: usize = 3;
const LSR: usize = 5;
const LSR_DATA: u8 = 1;
const LSR_ERROR: u8 = 0x1e;
const LSR_THRE: u8 = 1 << 5;

pub struct UartPump {
    rx: [u8; UART_BUFFER_BYTES],
    rx_length: usize,
    tx: [u8; UART_BUFFER_BYTES],
    tx_length: usize,
    tx_offset: usize,
    rx_sequence: u64,
    tx_sequence: u64,
    tx_eof: bool,
}

impl UartPump {
    pub const fn new() -> Self {
        Self {
            rx: [0; UART_BUFFER_BYTES],
            rx_length: 0,
            tx: [0; UART_BUFFER_BYTES],
            tx_length: 0,
            tx_offset: 0,
            rx_sequence: 0,
            tx_sequence: 0,
            tx_eof: false,
        }
    }

    pub fn initialize(registers: &mut impl UartRegisters) {
        let lcr = registers.read(LCR);
        registers.write(LCR, lcr & !0x80);
        registers.write(IER, 0);
        registers.write(IIR_FCR, 0x07);
    }

    /// Reading IIR is an effectful driver action, never an HS completion preflight.
    pub fn close_interrupt(registers: &mut impl UartRegisters) {
        let _ = registers.read(IIR_FCR);
        registers.write(IER, 0);
    }

    pub fn arm(&self, registers: &mut impl UartRegisters) {
        let receive = if self.rx_length < self.rx.len() { 1 } else { 0 };
        let transmit = if self.tx_offset < self.tx_length {
            2
        } else {
            0
        };
        registers.write(IER, receive | transmit);
    }

    /// One bounded turn. Bytes already removed from the UART/ByteSource remain owned here
    /// until the corresponding sink/THR accepts them; WouldBlock cannot discard a prefix.
    pub fn turn(
        &mut self,
        registers: &mut impl UartRegisters,
        execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    ) -> Result<bool, KernelCallError> {
        let handles = initial_handles();
        let mut progress = false;
        if self.rx_length != 0 {
            let result = execute(
                TrapCall::byte_sink_write(
                    handles[4],
                    self.rx.as_ptr() as u64,
                    self.rx_length as u64,
                )
                .map_err(KernelCallError::Kernel)?,
            )?;
            let result = ByteIoResult::from_write_words(result.words, self.rx_length as u64)
                .ok_or(KernelCallError::NonCanonicalSuccess)?;
            self.rx_sequence = result.readiness_sequence;
            match result.kind {
                ByteIoOutcomeKind::Bytes => {
                    let count = result.count as usize;
                    let previous_length = self.rx_length;
                    self.rx.copy_within(count..previous_length, 0);
                    self.rx_length -= count;
                    self.rx[self.rx_length..previous_length].zeroize();
                    progress = true;
                }
                ByteIoOutcomeKind::WouldBlock => {}
                _ => return Err(KernelCallError::Kernel(KernelStatus::WrongState)),
            }
        }
        if self.tx_offset == self.tx_length && !self.tx_eof {
            let result = execute(
                TrapCall::byte_source_read(
                    handles[5],
                    self.tx.as_mut_ptr() as u64,
                    self.tx.len() as u64,
                )
                .map_err(KernelCallError::Kernel)?,
            )?;
            let result = ByteIoResult::from_read_words(result.words, self.tx.len() as u64)
                .ok_or(KernelCallError::NonCanonicalSuccess)?;
            self.tx_sequence = result.readiness_sequence;
            match result.kind {
                ByteIoOutcomeKind::Bytes => {
                    self.tx_offset = 0;
                    self.tx_length = result.count as usize;
                    progress = true;
                }
                ByteIoOutcomeKind::WouldBlock => {}
                ByteIoOutcomeKind::EndOfFile => self.tx_eof = true,
                _ => return Err(KernelCallError::NonCanonicalSuccess),
            }
        }
        for _ in 0..UART_IO_BYTES_PER_TURN {
            let status = registers.read(LSR);
            if status & LSR_ERROR != 0 {
                return Err(KernelCallError::Kernel(KernelStatus::WrongState));
            }
            let mut moved = false;
            if status & LSR_DATA != 0 && self.rx_length < self.rx.len() {
                self.rx[self.rx_length] = registers.read(0);
                self.rx_length += 1;
                moved = true;
            }
            if status & LSR_THRE != 0 && self.tx_offset < self.tx_length {
                registers.write(0, self.tx[self.tx_offset]);
                self.tx_offset += 1;
                moved = true;
            }
            progress |= moved;
            if !moved {
                break;
            }
        }
        Ok(progress)
    }
}

impl Default for UartPump {
    fn default() -> Self {
        Self::new()
    }
}

fn deadline(
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<AbsoluteDeadline, KernelCallError> {
    boot_invocation::deadline(initial_handles()[2], UART_CALL_TICKS, execute)
}

fn snapshot(
    bytes: &[u8],
    control_page: &mut [u8; 4096],
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<ControlBufferSnapshot, KernelCallError> {
    boot_invocation::snapshot_public_descriptor(initial_handles()[0], bytes, control_page, end, execute)
}

fn close_buffer(
    buffer: ControlBufferSnapshot,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    execute(TrapCall::close_control_buffer(buffer.handle()).map_err(KernelCallError::Kernel)?)
        .and_then(KernelCallSuccess::expect_empty)
}

pub fn map_uart(
    control_page: &mut [u8; 4096],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<u64, KernelCallError> {
    wait_for_device(execute)?;
    let memory_error = |error| match error {
        MemoryError::Kernel(error) | MemoryError::DescriptorClose(error) => error,
        _ => KernelCallError::NonCanonicalSuccess,
    };
    let handles = initial_handles();
    // MM admission uses the client's existing per-attempt/grant lifetime. DeviceMap gets
    // its own call window after the reservation is available.
    let mut memory = AnonymousMemory::new(
        handles[0], handles[2], handles[3], 0, UART_CALL_TICKS, UART_CALL_TICKS,
    ).map_err(memory_error)?;
    let request = MmSystemMemoryRequest::Reserve {
        request: memory.next_request_id().map_err(memory_error)?,
        spec: MmDeviceLayoutSpec::new(1, 12, true).unwrap(),
    };
    memory.begin(request).map_err(memory_error)?;
    let (reservation, gva) = loop {
        if let Progress::Completed { reply, .. } = memory.poll_with(execute).map_err(memory_error)? {
            break match reply {
                MmSystemMemoryReply::Reserved { reservation, gva } => (reservation, gva),
                _ => return Err(KernelCallError::Kernel(KernelStatus::WrongState)),
            };
        }
    };
    let descriptor = DeviceMmioMapDescriptor::new(0, 1, reservation, 0, gva, 4096, true)
        .ok_or(KernelCallError::NonCanonicalSuccess)?;
    let end = deadline(execute)?;
    let buffer = snapshot(&descriptor.to_le_bytes(), control_page, end, execute)?;
    let result = execute(
        TrapCall::device_map_mmio(device_handle(), buffer.handle(), end)
            .map_err(KernelCallError::Kernel)?,
    )
    .and_then(|result| result.expect_device_mmio_map(descriptor));
    close_buffer(buffer, execute)?;
    result?;
    Ok(gva)
}

fn wait_for_device(
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    loop {
        let end = deadline(execute)?;
        let wait = TrapCall::wait_device(device_handle(), DEVICE_READY_MASK, 0, end)
            .map_err(KernelCallError::Kernel)?;
        match execute(wait).and_then(DeviceWaitResult::from_call_success) {
            // The kernel resolves the real Device and armed source before checking expiry.
            Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)) => return Ok(()),
            Err(KernelCallError::Kernel(KernelStatus::InvalidHandle)) => {
                execute(TrapCall::yield_now()).and_then(KernelCallSuccess::expect_empty)?;
            }
            Ok(observation) if observation.terminal() =>
                return Err(KernelCallError::Kernel(KernelStatus::ProviderDead)),
            Ok(_) => return Ok(()),
            Err(error) => return Err(error),
        }
    }
}

pub fn report_ready(
    control_page: &mut [u8; 4096],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    let h = initial_handles();
    boot_invocation::report_node_ready_with(
        h[0], h[1], h[2], UART_CALL_TICKS, control_page, execute,
    ).map(|_| ())
}

pub fn run(
    mut registers: impl UartRegisters,
    control_page: &mut [u8; 4096],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    let mut pump = UartPump::new();
    UartPump::initialize(&mut registers);
    report_ready(control_page, execute)?;
    let mut device_sequence = 0;
    loop {
        if pump.turn(&mut registers, execute)? {
            pump.arm(&mut registers);
            execute(TrapCall::yield_now()).and_then(KernelCallSuccess::expect_empty)?;
            continue;
        }
        pump.arm(&mut registers);
        let handles = initial_handles();
        let mut specs = [WaitSpec {
            target: device_handle(),
            interests: DEVICE_READY_MASK,
            flags: 0,
            expected: device_sequence,
            user_key: 0,
        }; 3];
        let mut count = 1;
        if pump.rx_length != 0 {
            specs[count] = WaitSpec {
                target: handles[4],
                interests: BYTE_SINK_BROKEN,
                flags: 0,
                expected: pump.rx_sequence,
                user_key: 1,
            };
            count += 1;
        }
        if pump.tx_offset == pump.tx_length && !pump.tx_eof {
            specs[count] = WaitSpec {
                target: handles[5],
                interests: BYTE_SOURCE_READABLE | BYTE_SOURCE_EOF,
                flags: 0,
                expected: pump.tx_sequence,
                user_key: 2,
            };
            count += 1;
        }
        let mut bytes = [0; WaitSpec::BYTE_LEN * 3];
        for (index, spec) in specs[..count].iter().enumerate() {
            bytes[index * WaitSpec::BYTE_LEN..(index + 1) * WaitSpec::BYTE_LEN]
                .copy_from_slice(&spec.to_le_bytes());
        }
        let end = deadline(execute)?;
        let buffer = snapshot(&bytes[..count * WaitSpec::BYTE_LEN], control_page, end, execute)?;
        let result = execute(
            TrapCall::wait_many(buffer.handle(), count as u8, end)
                .map_err(KernelCallError::Kernel)?,
        )
        .and_then(|result| WaitManyResult::from_call_success(result, count as u8));
        close_buffer(buffer, execute)?;
        let observation = match result {
            Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)) => continue,
            other => other?,
        };
        if observation.user_key() == 0 {
            device_sequence = observation.readiness_sequence();
            if observation.readiness() & DEVICE_READY_TERMINAL != 0 {
                return Ok(());
            }
            if observation.readiness() & DEVICE_READY_INTERRUPT_PENDING != 0 {
                UartPump::close_interrupt(&mut registers);
                pump.turn(&mut registers, execute)?;
                execute(
                    TrapCall::device_acknowledge_interrupt(device_handle(), device_sequence)
                        .map_err(KernelCallError::Kernel)?,
                )
                .and_then(|result| result.expect_device_interrupt_ack(device_sequence))?;
                pump.arm(&mut registers);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::{collections::VecDeque, vec::Vec};

    #[test]
    fn uart_waits_for_the_published_device_before_reserving_mm_layout() {
        use shared::kernel_abi::{decode_request, CurrentExecutionRequest, DecodedKernelRequest,
            WaitArguments};
        let mut waits = 0;
        let mut yields = 0;
        let mut clocks = 0;
        let mut execute = |call: TrapCall| match decode_request(call.call() as u64, call.words()).unwrap() {
            DecodedKernelRequest::CapInvoke(request) => {
                assert_eq!(request.target, initial_handles()[2]);
                assert_eq!(request.control.operation(), shared::kernel_abi::CLOCK_OPERATION_NOW);
                clocks += 1;
                Ok(KernelCallSuccess { words: [100, 9, 10_000_000] })
            }
            DecodedKernelRequest::WaitControl(request) => {
                assert_eq!(request.deadline, AbsoluteDeadline::new(100 + UART_CALL_TICKS, 9));
                assert_eq!(request.arguments, WaitArguments::One {
                    target: device_handle(), interests: DEVICE_READY_MASK, expected: 0 });
                waits += 1;
                Err(KernelCallError::Kernel(if waits == 1 {
                    KernelStatus::InvalidHandle
                } else { KernelStatus::DeadlineExceeded }))
            }
            DecodedKernelRequest::CurrentExecution(CurrentExecutionRequest::Yield) => {
                yields += 1;
                Ok(KernelCallSuccess { words: [0; 3] })
            }
            other => panic!("unexpected activation wait call: {other:?}"),
        };
        wait_for_device(&mut execute).unwrap();
        assert_eq!((waits, yields, clocks), (2, 1, 2));
    }

    #[test]
    fn uart_report_ready_keeps_public_snapshot_across_queue_backpressure() {
        use shared::kernel_abi::{
            decode_request, pack_wait_observation, AbsoluteDeadline, CurrentExecutionRequest, DecodedKernelRequest,
            HandleAttachment, InvocationDescriptorHeader, InvocationResultEnvelope, InvokeMode,
            KernelStatus, WaitArguments, INVOCATION_OPERATION_TAKE_RESULT,
            INVOCATION_TERMINAL, META_OPERATION_CLOSE, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
        };
        use shared::namespace::{NamespaceStatus, ReportNodeReadyRequest};

        let handles = initial_handles();
        let end = AbsoluteDeadline::new(800, 9);
        let invocation = RawHandle::new(20, 1, shared::kernel_abi::HandleType::Invocation).unwrap();
        let snapshot = RawHandle::new(21, 1, shared::kernel_abi::HandleType::Buffer).unwrap();
        let mut page = [0xa5; 4096];
        let page_address = page.as_ptr() as u64;
        let (mut snapshot_seen, mut start_seen, mut wait_seen, mut take_seen) = (false, false, false, false);
        let (mut buffer_closed, mut invocation_closed) = (false, false);
        let (mut snapshots, mut starts, mut yields) = (0, 0, 0);
        let mut execute = |call: TrapCall| match decode_request(call.call() as u64, call.words()).unwrap() {
            DecodedKernelRequest::CapInvoke(r) if r.target == handles[1]
                && r.control.operation() == shared::namespace::DESCRIBE_GRANT =>
                Ok(KernelCallSuccess { words: [1_000, 9, end.ticks] }),
            DecodedKernelRequest::CapInvoke(r) if r.target == handles[0]
                && r.control.operation() == PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER => {
                snapshot_seen = true;
                snapshots += 1;
                assert_eq!(r.inline_words, [page_address, shared::namespace::HANDOFF_DESCRIPTOR_BYTES as u64]);
                let bytes = unsafe { core::slice::from_raw_parts(page_address as *const u8, r.inline_words[1] as usize) };
                let expected = ReportNodeReadyRequest::new(handles[1], end).unwrap().encode_descriptor();
                assert_eq!(bytes, expected);
                let header = InvocationDescriptorHeader::from_le_bytes(bytes[..32].try_into().unwrap());
                assert!(header.has_valid_fixed_fields());
                assert_eq!(header.attachment_count, 1);
                let attachment = HandleAttachment::from_le_bytes(bytes[32..].try_into().unwrap());
                assert!(attachment.is_well_formed());
                assert_eq!(attachment.handle, handles[1]);
                Ok(KernelCallSuccess { words: [snapshot.raw(), bytes.len() as u64, 0] })
            }
            DecodedKernelRequest::CapInvoke(r) if r.target == handles[1]
                && r.control.operation() == shared::namespace::REPORT_NODE_READY => {
                start_seen = true;
                starts += 1;
                assert!(!buffer_closed);
                assert_eq!(r.control.mode(), InvokeMode::Start);
                assert_eq!(r.control.attachment_count(), 1);
                assert_eq!(r.inline_words, [0; 2]);
                assert_eq!(r.deadline, end);
                assert_eq!(r.descriptor, snapshot);
                assert!(unsafe {
                    core::slice::from_raw_parts(page_address as *const u8, 4096)
                        .iter()
                        .all(|byte| *byte == 0)
                });
                if starts <= 2 {
                    Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
                } else {
                    Ok(KernelCallSuccess { words: [invocation.raw(), 0, 0] })
                }
            }
            DecodedKernelRequest::CurrentExecution(CurrentExecutionRequest::Yield) => {
                yields += 1;
                if yields == 1 {
                    Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
                } else {
                    Ok(KernelCallSuccess { words: [0; 3] })
                }
            }
            DecodedKernelRequest::WaitControl(r) => {
                wait_seen = true;
                assert_eq!(r.arguments, WaitArguments::One { target: invocation, interests: INVOCATION_TERMINAL, expected: 0 });
                assert_eq!(r.deadline, end);
                Ok(KernelCallSuccess { words: [0, 1, pack_wait_observation(0, INVOCATION_TERMINAL)] })
            }
            DecodedKernelRequest::CapInvoke(r) if r.target == invocation
                && r.control.operation() == INVOCATION_OPERATION_TAKE_RESULT => {
                take_seen = true;
                let envelope = InvocationResultEnvelope {
                    transport_status: KernelStatus::Success,
                    provider_status: NamespaceStatus::Ok as u32,
                    delivery_status: KernelStatus::Success,
                    result_attachment_count: 0,
                    delivered_attachment_count: 0,
                    inline_words: [7, 1],
                    attachments: [RawHandle::INVALID; shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize],
                };
                let output = unsafe { core::slice::from_raw_parts_mut(r.inline_words[0] as *mut u8, r.inline_words[1] as usize) };
                Ok(KernelCallSuccess { words: [envelope.encode(output).unwrap() as u64, 0, 0] })
            }
            DecodedKernelRequest::CapInvoke(r) if r.control.operation() == META_OPERATION_CLOSE
                && r.target == snapshot => { buffer_closed = true; Ok(KernelCallSuccess { words: [0; 3] }) }
            DecodedKernelRequest::CapInvoke(r) if r.control.operation() == META_OPERATION_CLOSE
                && r.target == invocation => { invocation_closed = true; Ok(KernelCallSuccess { words: [0; 3] }) }
            other => panic!("unexpected UART Ready call: {other:?}"),
        };

        let ready = boot_invocation::report_node_ready_with(
            handles[0], handles[1], handles[2], UART_CALL_TICKS, &mut page, &mut execute,
        ).unwrap();
        assert_eq!(ready.child_epoch(), Some(7));
        assert_eq!(ready.sequence(), Some(1));
        drop(execute);
        assert!(snapshot_seen && start_seen && wait_seen && take_seen && buffer_closed && invocation_closed);
        assert_eq!((snapshots, starts, yields), (1, 3, 3));
        assert!(page.iter().all(|byte| *byte == 0));
    }

    #[test]
    fn uart_device_reserve_wouldblock_replays_through_native_memory_before_map() {
        use shared::kernel_abi::{
            decode_request, pack_wait_observation, AbsoluteDeadline, CurrentExecutionRequest,
            DecodedKernelRequest, DeviceMmioMapDescriptor, InvocationResultEnvelope,
            KernelStatus, RawHandle, VirtualLayoutReservationId,
            WaitArguments, INVOCATION_OPERATION_TAKE_RESULT, INVOCATION_TERMINAL,
            META_OPERATION_CLOSE,
            PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
        };
        use shared::memory_service::{
            MmDeviceLayoutSpec, MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
        };

        let invocation = RawHandle::new(20, 1, shared::kernel_abi::HandleType::Invocation).unwrap();
        let snapshot = RawHandle::new(21, 1, shared::kernel_abi::HandleType::Buffer).unwrap();
        let reservation = VirtualLayoutReservationId::new(3, 7).unwrap();
        let gva = 0x4000;
        let mut clock_ticks = 0;
        let mut waits = 0;
        let mut starts = Vec::new();
        let mut successful_starts = 0;
        let mut yields = 0;
        let mut takes = 0;
        let mut invocation_closes = 0;
        let mut descriptor_closes = 0;
        let mut snapshots = 0;
        let mut descriptor_bytes = Vec::new();
        let mut mapped_descriptor = None;
        let mut execute = |call: TrapCall| {
            match decode_request(call.call() as u64, call.words()).unwrap() {
                DecodedKernelRequest::CapInvoke(request)
                    if request.target == initial_handles()[2] =>
                {
                    assert_eq!(request.control.operation(), shared::kernel_abi::CLOCK_OPERATION_NOW);
                    clock_ticks += 100;
                    Ok(KernelCallSuccess { words: [clock_ticks, 9, 10_000_000] })
                }
                DecodedKernelRequest::WaitControl(request) => {
                    waits += 1;
                    match request.arguments {
                        WaitArguments::One { target, interests, .. } if target == device_handle() => {
                            assert_eq!(interests, DEVICE_READY_MASK);
                            assert_eq!(request.deadline, AbsoluteDeadline::new(100 + UART_CALL_TICKS, 9));
                            Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded))
                        }
                        WaitArguments::One { target, .. } if target == invocation => {
                            Ok(KernelCallSuccess {
                                words: [0, 1, pack_wait_observation(0, INVOCATION_TERMINAL)],
                            })
                        }
                        other => panic!("unexpected UART wait arguments: {other:?}"),
                    }
                }
                DecodedKernelRequest::CurrentExecution(CurrentExecutionRequest::Yield) => {
                    yields += 1;
                    clock_ticks += 2 * UART_CALL_TICKS;
                    Ok(KernelCallSuccess { words: [0; 3] })
                }
                DecodedKernelRequest::CapInvoke(request)
                    if request.target == initial_handles()[0]
                        && request.control.operation()
                            == PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER =>
                {
                    snapshots += 1;
                    assert_eq!(request.deadline, AbsoluteDeadline::new(400 + 3 * UART_CALL_TICKS, 9));
                    let bytes = unsafe {
                        core::slice::from_raw_parts(
                            request.inline_words[0] as *const u8,
                            request.inline_words[1] as usize,
                        )
                    };
                    descriptor_bytes.clear();
                    descriptor_bytes.extend_from_slice(bytes);
                    Ok(KernelCallSuccess { words: [snapshot.raw(), bytes.len() as u64, 0] })
                }
                DecodedKernelRequest::CapInvoke(request)
                    if request.target == initial_handles()[3]
                        && request.control.operation()
                            == MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT =>
                {
                    assert_eq!(request.descriptor, RawHandle::INVALID);
                    assert_eq!(request.inline_words[0], 1);
                    assert_eq!(
                        MmDeviceLayoutSpec::from_word(request.inline_words[1]),
                        Some(MmDeviceLayoutSpec::new(1, 12, true).unwrap())
                    );
                    starts.push((request.inline_words[0], request.deadline));
                    if starts.len() == 1 {
                        Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
                    } else {
                        successful_starts += 1;
                        Ok(KernelCallSuccess { words: [invocation.raw(), 0, 0] })
                    }
                }
                DecodedKernelRequest::CapInvoke(request)
                    if request.target == invocation
                        && request.control.operation() == INVOCATION_OPERATION_TAKE_RESULT =>
                {
                    takes += 1;
                    let reply = shared::memory_service::MmSystemMemoryReply::Reserved {
                        reservation,
                        gva,
                    };
                    let envelope = InvocationResultEnvelope {
                        transport_status: KernelStatus::Success,
                        provider_status: reply.provider_status() as u32,
                        delivery_status: KernelStatus::Success,
                        result_attachment_count: 0,
                        delivered_attachment_count: 0,
                        inline_words: reply.inline_words(),
                        attachments: [RawHandle::INVALID; shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize],
                    };
                    let output = unsafe {
                        core::slice::from_raw_parts_mut(
                            request.inline_words[0] as *mut u8,
                            request.inline_words[1] as usize,
                        )
                    };
                    let length = envelope.encode(output).unwrap();
                    Ok(KernelCallSuccess { words: [length as u64, 0, 0] })
                }
                DecodedKernelRequest::CapInvoke(request)
                    if request.target == snapshot
                        && request.control.operation() == META_OPERATION_CLOSE =>
                {
                    descriptor_closes += 1;
                    Ok(KernelCallSuccess { words: [0; 3] })
                }
                DecodedKernelRequest::CapInvoke(request)
                    if request.target == invocation
                        && request.control.operation() == META_OPERATION_CLOSE =>
                {
                    invocation_closes += 1;
                    Ok(KernelCallSuccess { words: [0; 3] })
                }
                DecodedKernelRequest::CapInvoke(request)
                    if request.target == device_handle()
                        && request.control.operation()
                            == shared::kernel_abi::DEVICE_OPERATION_MAP_MMIO =>
                {
                    assert_eq!(request.descriptor, snapshot);
                    let bytes: [u8; DeviceMmioMapDescriptor::BYTE_LEN] =
                        descriptor_bytes.as_slice().try_into().unwrap();
                    let descriptor = DeviceMmioMapDescriptor::from_le_bytes(bytes);
                    assert!(descriptor.is_well_formed());
                    mapped_descriptor = Some(descriptor);
                    assert_eq!(descriptor.layout_reservation(), Some(reservation));
                    assert_eq!(descriptor.gva(), gva);
                    Ok(KernelCallSuccess {
                        words: [descriptor.mapping_key(), descriptor.gva(), descriptor.length()],
                    })
                }
                other => panic!("unexpected UART map call: {other:?}"),
            }
        };

        let mut control_page = [0; 4096];
        assert_eq!(map_uart(&mut control_page, &mut execute).unwrap(), gva);
        let first_start = AbsoluteDeadline::new(200 + UART_CALL_TICKS, 9);
        let second_start = AbsoluteDeadline::new(300 + 3 * UART_CALL_TICKS, 9);
        assert_eq!(waits, 2);
        assert_eq!(yields, 1);
        assert_eq!(starts, [(1, first_start), (1, second_start)]);
        assert_eq!(successful_starts, 1);
        assert_eq!(takes, 1);
        assert_eq!(invocation_closes, 1);
        assert_eq!(descriptor_closes, 1);
        assert_eq!(snapshots, 1);
        let descriptor = mapped_descriptor.unwrap();
        assert_eq!(descriptor.layout_reservation(), Some(reservation));
        assert_eq!(descriptor.gva(), gva);
    }

    #[derive(Default)]
    struct Registers {
        rx: VecDeque<u8>,
        tx: Vec<u8>,
        writes: Vec<(usize, u8)>,
        lcr: u8,
    }
    impl UartRegisters for Registers {
        fn read(&mut self, offset: usize) -> u8 {
            match offset {
                0 => self.rx.pop_front().unwrap(),
                LCR => self.lcr,
                LSR => LSR_THRE | u8::from(!self.rx.is_empty()),
                _ => 0,
            }
        }
        fn write(&mut self, offset: usize, value: u8) {
            self.writes.push((offset, value));
            if offset == 0 {
                self.tx.push(value);
            }
        }
    }

    #[test]
    fn uart_retains_received_prefix_across_backpressure_and_partial_acceptance() {
        let mut registers = Registers {
            rx: VecDeque::from([b'a', b'b']),
            ..Default::default()
        };
        let mut pump = UartPump::new();
        let mut accepted = Vec::new();
        let mut blocked = true;
        let mut execute = |call: TrapCall| {
            let words = call.words().words;
            let kind = RawHandle::from_raw_unchecked(words[0])
                .decode()
                .unwrap()
                .kind;
            let result = if kind == shared::kernel_abi::HandleType::ByteSink {
                if blocked {
                    ByteIoResult::would_block(7)
                } else {
                    accepted.push(unsafe { *(words[4] as *const u8) });
                    ByteIoResult::bytes(1, 8)
                }
            } else {
                ByteIoResult::would_block(3)
            };
            Ok(KernelCallSuccess {
                words: result.to_result_words(),
            })
        };
        assert!(pump.turn(&mut registers, &mut execute).unwrap());
        assert!(!pump.turn(&mut registers, &mut execute).unwrap());
        assert_eq!(&pump.rx[..pump.rx_length], b"ab");
        drop(execute);
        blocked = false;
        let mut execute = |call: TrapCall| {
            let words = call.words().words;
            let kind = RawHandle::from_raw_unchecked(words[0])
                .decode()
                .unwrap()
                .kind;
            Ok(KernelCallSuccess {
                words: if kind == shared::kernel_abi::HandleType::ByteSink {
                    assert!(!blocked);
                    accepted.push(unsafe { *(words[4] as *const u8) });
                    ByteIoResult::bytes(1, 8).to_result_words()
                } else {
                    ByteIoResult::would_block(3).to_result_words()
                },
            })
        };
        pump.turn(&mut registers, &mut execute).unwrap();
        assert_eq!(&pump.rx[..pump.rx_length], b"b");
        assert!(pump.rx[pump.rx_length..].iter().all(|byte| *byte == 0));
        pump.turn(&mut registers, &mut execute).unwrap();
        assert_eq!(pump.rx_length, 0);
        assert!(pump.rx.iter().all(|byte| *byte == 0));
        assert_eq!(accepted, b"ab");
    }

    #[test]
    fn uart_transmit_is_bounded_and_keeps_the_unsent_suffix() {
        let mut pump = UartPump::new();
        let mut registers = Registers::default();
        let mut reads = 0;
        let mut execute = |call: TrapCall| {
            reads += 1;
            let words = call.words().words;
            assert_eq!(words[0], initial_handles()[5].raw());
            unsafe { core::ptr::write_bytes(words[4] as *mut u8, b'x', UART_BUFFER_BYTES) };
            Ok(KernelCallSuccess {
                words: ByteIoResult::bytes(UART_BUFFER_BYTES as u64, 2).to_result_words(),
            })
        };
        assert!(pump.turn(&mut registers, &mut execute).unwrap());
        assert_eq!(pump.tx_offset, UART_IO_BYTES_PER_TURN);
        assert!(pump.turn(&mut registers, &mut execute).unwrap());
        assert_eq!(pump.tx_offset, UART_IO_BYTES_PER_TURN * 2);
        assert_eq!(reads, 1);
        assert_eq!(registers.tx.len(), UART_IO_BYTES_PER_TURN * 2);
        pump.arm(&mut registers);
        assert_eq!(registers.writes.last(), Some(&(IER, 3)));
        UartPump::close_interrupt(&mut registers);
        assert_eq!(registers.writes.last(), Some(&(IER, 0)));
    }
}
