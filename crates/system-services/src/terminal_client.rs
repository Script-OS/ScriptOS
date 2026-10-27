//! NORMAL Assembler client for its machine-approved local Terminal peer.
//! The caller supplies the original slot-9 endpoint, slot-1 clock and slot-4 MM Borrow window.
//! This module keeps no registry or provider selector and sends no User/LaunchAuthority value.
use crate::boot_invocation as io;
use runtime_native::trap::{
    self, InvocationStartResult, KernelCallError, KernelCallSuccess, TrapCall,
};
use shared::{
    kernel_abi::{
        HandleAttachment, InvocationDescriptorHeader, InvocationResultEnvelope, KernelStatus,
        RawHandle, TransferMode, BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE, KERNEL_ABI_REVISION,
    },
    terminal_service as terminal,
};
use zeroize::Zeroize;

pub const WINDOW_BYTES: usize = 4096;

/// Acquire the signed key-4 NORMAL Assembler MM Borrow window at its linker-approved page.
/// `request` continues the caller's original MM request stream after its existing windows.
pub fn acquire_buffer(
    clock: RawHandle,
    mm: RawHandle,
    request: u64,
    page: *mut u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawHandle, KernelCallError> {
    if page.is_null() || page as usize % WINDOW_BYTES != 0 {
        return Err(KernelCallError::Kernel(KernelStatus::InvalidDescriptor));
    }
    crate::workspace_client::acquire_window(
        clock,
        mm,
        request,
        shared::system_boot::ASSEMBLER_TERMINAL_PROFILE_KEY,
        page,
        execute,
    )
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Input,
    Protocol,
    Kernel(KernelCallError),
    Provider(terminal::Status),
}

impl From<KernelCallError> for Error {
    fn from(error: KernelCallError) -> Self {
        Self::Kernel(error)
    }
}

fn kernel(status: KernelStatus) -> Error {
    Error::Kernel(KernelCallError::Kernel(status))
}

struct Session {
    id: u64,
    epoch: u64,
    foreground_epoch: u64,
}

pub struct TerminalClient {
    process: RawHandle,
    clock: RawHandle,
    endpoint: RawHandle,
    buffer: RawHandle,
    page: *mut u8,
    session: Option<Session>,
}

impl TerminalClient {
    /// # Safety
    /// `buffer` is the original exclusive MM Buffer for `page`, covering one aligned 4KiB
    /// NORMAL Assembler Terminal window. The page cannot alias Rust data during IPC.
    pub unsafe fn new(
        process: RawHandle,
        clock: RawHandle,
        endpoint: RawHandle,
        buffer: RawHandle,
        page: *mut u8,
    ) -> Result<Self, Error> {
        for (handle, kind) in [
            (process, shared::kernel_abi::HandleType::Process),
            (clock, shared::kernel_abi::HandleType::Clock),
            (endpoint, shared::kernel_abi::HandleType::Endpoint),
            (buffer, shared::kernel_abi::HandleType::Buffer),
        ] {
            if handle.decode().is_none_or(|parts| parts.kind != kind) {
                return Err(Error::Input);
            }
        }
        if page.is_null() || page as usize % 4096 != 0 {
            return Err(Error::Input);
        }
        Ok(Self {
            process,
            clock,
            endpoint,
            buffer,
            page,
            session: None,
        })
    }

    /// Prepare a detached seat for one one-shot admission sequence.
    pub fn prepare(
        &mut self,
        admission_sequence: u64,
        execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    ) -> Result<(), Error> {
        if self.session.is_some() || admission_sequence == 0 {
            return Err(Error::Input);
        }
        let request = terminal::Request::PrepareDetached { admission_sequence };
        match self.call(request, execute)? {
            terminal::Reply::Prepared {
                session_id,
                session_epoch,
            } => {
                self.session = Some(Session {
                    id: session_id,
                    epoch: session_epoch,
                    foreground_epoch: 0,
                });
                Ok(())
            }
            _ => Err(Error::Protocol),
        }
    }

    pub fn attach(&mut self, execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>) -> Result<(), Error> {
        self.set_foreground(0, execute)
    }

    /// Advance the current foreground group. Retrying the current epoch is idempotent.
    pub fn set_foreground(&mut self, foreground_epoch: u64,
        execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>) -> Result<(), Error> {
        let session = self.session.as_ref().ok_or(Error::Input)?;
        if foreground_epoch < session.foreground_epoch { return Err(Error::Input); }
        match self.call(terminal::Request::Attach {
            session_id: session.id, session_epoch: session.epoch, foreground_epoch,
        }, execute)? {
            terminal::Reply::Attached => {
                self.session.as_mut().unwrap().foreground_epoch = foreground_epoch;
                Ok(())
            }
            _ => Err(Error::Protocol),
        }
    }

    pub fn foreground_epoch(&self) -> Option<u64> {
        self.session.as_ref().map(|session| session.foreground_epoch)
    }

    /// Read at most 256 bytes and return the provider's actual partial count.
    pub fn read(&mut self, output: &mut [u8], execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>) -> Result<usize, Error> {
        let length = output.len().min(terminal::MAX_IO_BYTES as usize);
        if length == 0 {
            return Ok(0);
        }
        let session = self.session.as_ref().ok_or(Error::Input)?;
        let request = terminal::Request::ReadInput {
            session_id: session.id,
            session_epoch: session.epoch,
            maximum: length as u64,
        };
        let result = self.call(request, execute);
        let bytes = match result {
            Ok(terminal::Reply::Read { bytes }) => {
                usize::try_from(bytes).map_err(|_| Error::Protocol)
            }
            Ok(_) => Err(Error::Protocol),
            Err(error) => Err(error),
        };
        let result = match bytes {
            Ok(bytes) if bytes <= length => {
                unsafe {
                    core::ptr::copy_nonoverlapping(self.page, output.as_mut_ptr(), bytes);
                }
                Ok(bytes)
            }
            Ok(_) => Err(Error::Protocol),
            Err(error) => Err(error),
        };
        unsafe {
            core::slice::from_raw_parts_mut(self.page, 4096).zeroize();
        }
        result
    }

    /// Write at most 256 bytes and return the provider's actual partial count.
    pub fn write(&mut self, input: &[u8], execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>) -> Result<usize, Error> {
        let length = input.len().min(terminal::MAX_IO_BYTES as usize);
        if length == 0 {
            return Ok(0);
        }
        let session = self.session.as_ref().ok_or(Error::Input)?;
        unsafe {
            core::ptr::copy_nonoverlapping(input.as_ptr(), self.page, length);
        }
        let request = terminal::Request::WriteOutput {
            session_id: session.id,
            session_epoch: session.epoch,
            bytes: length as u64,
        };
        let result = match self.call(request, execute) {
            Ok(terminal::Reply::Written { bytes }) if bytes <= length as u64 => Ok(bytes as usize),
            Ok(_) => Err(Error::Protocol),
            Err(error) => Err(error),
        };
        unsafe {
            core::slice::from_raw_parts_mut(self.page, 4096).zeroize();
        }
        result
    }

    pub fn poll(&mut self, execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>) -> Result<(u64, u64), Error> {
        let session = self.session.as_ref().ok_or(Error::Input)?;
        match self.call(
            terminal::Request::PollControl {
                session_id: session.id,
                session_epoch: session.epoch,
            },
            execute,
        )? {
            terminal::Reply::Control {
                foreground_epoch,
                events,
            } => Ok((foreground_epoch, events)),
            _ => Err(Error::Protocol),
        }
    }

    pub fn close(&mut self, execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>) -> Result<(), Error> {
        let session = self.session.as_ref().ok_or(Error::Input)?;
        match self.call(
            terminal::Request::Close {
                session_id: session.id,
                session_epoch: session.epoch,
            },
            execute,
        )? {
            terminal::Reply::Closed => {
                self.session = None;
                Ok(())
            }
            _ => Err(Error::Protocol),
        }
    }

    fn call(
        &mut self,
        request: terminal::Request,
        execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    ) -> Result<terminal::Reply, Error> {
        let (operation, inline_count, inline, descriptor_words, descriptor_count) = match request {
            terminal::Request::PrepareDetached { admission_sequence } => (
                terminal::PREPARE_DETACHED,
                1,
                [admission_sequence, 0],
                [0; 4],
                0,
            ),
            terminal::Request::Attach {
                session_id,
                session_epoch,
                foreground_epoch,
            } => (
                terminal::ATTACH,
                2,
                [session_id, session_epoch],
                [foreground_epoch, 0, 0, 0],
                1,
            ),
            terminal::Request::ReadInput {
                session_id,
                session_epoch,
                maximum,
            } => (
                terminal::READ_INPUT,
                0,
                [0; 2],
                [session_id, session_epoch, maximum, 0],
                4,
            ),
            terminal::Request::WriteOutput {
                session_id,
                session_epoch,
                bytes,
            } => (
                terminal::WRITE_OUTPUT,
                0,
                [0; 2],
                [session_id, session_epoch, bytes, 0],
                4,
            ),
            terminal::Request::PollControl {
                session_id,
                session_epoch,
            } => (
                terminal::POLL_CONTROL,
                2,
                [session_id, session_epoch],
                [0; 4],
                0,
            ),
            terminal::Request::Close {
                session_id,
                session_epoch,
            } => (
                terminal::CLOSE,
                2,
                [session_id, session_epoch],
                [0; 4],
                0,
            ),
        };
        let buffered = descriptor_count == 4;
        if terminal::Request::from_words(
            operation,
            inline_count,
            inline,
            descriptor_count,
            &descriptor_words[..descriptor_count as usize],
        ) != Some(request)
        {
            return Err(Error::Input);
        }
        let end = io::deadline(self.clock, terminal::TERMINAL_CALL_TICKS, &mut |call| {
            execute(call)
        })?;
        let mut descriptor =
            [0u8; InvocationDescriptorHeader::BYTE_LEN + 4 * 8 + HandleAttachment::BYTE_LEN];
        let descriptor_handle = if descriptor_count != 0 {
            let at = InvocationDescriptorHeader::BYTE_LEN + descriptor_count as usize * 8;
            let total = at + if buffered { HandleAttachment::BYTE_LEN } else { 0 };
            descriptor[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(
                &InvocationDescriptorHeader {
                    abi_revision: KERNEL_ABI_REVISION,
                    header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
                    flags: 0,
                    word_count: descriptor_count as u16,
                    attachment_count: u16::from(buffered),
                    words_offset: InvocationDescriptorHeader::BYTE_LEN as u32,
                    attachments_offset: at as u32,
                    total_bytes: total as u32,
                    context_handle_low: 0,
                    context_handle_high: 0,
                }
                .to_le_bytes(),
            );
            for (bytes, word) in descriptor[InvocationDescriptorHeader::BYTE_LEN..at]
                .chunks_exact_mut(8)
                .zip(&descriptor_words[..descriptor_count as usize])
            {
                bytes.copy_from_slice(&word.to_le_bytes());
            }
            if buffered { descriptor[at..total].copy_from_slice(
                &HandleAttachment {
                    handle: self.buffer,
                    rights: BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
                    deadline_ticks: end.ticks,
                    operation_budget_ceiling: 1,
                    deadline_epoch: end.clock_epoch,
                    transfer_mode: TransferMode::Borrow as u8,
                    delegation_depth: 0,
                    reserved: 0,
                }
                .to_le_bytes(),
            ); }
            let snapshot = execute(
                TrapCall::snapshot_control_buffer(
                    self.process,
                    descriptor.as_ptr() as u64,
                    total as u64,
                    end,
                )
                .map_err(kernel)?,
            )
            .and_then(|result| {
                trap::ControlBufferSnapshot::from_call_success(result, total as u64)
            })?;
            let started = execute(
                TrapCall::endpoint_invoke_start(
                    self.endpoint,
                    operation,
                    inline_count,
                    inline,
                    snapshot.handle(),
                    u8::from(buffered),
                    end,
                )
                .map_err(kernel)?,
            )
            .and_then(InvocationStartResult::from_call_success);
            let close_descriptor =
                execute(TrapCall::close_control_buffer(snapshot.handle()).map_err(kernel)?)
                    .and_then(KernelCallSuccess::expect_empty);
            let invocation = started?.invocation();
            let result = io::take_terminal(
                invocation,
                end,
                self.clock,
                terminal::TERMINAL_CALL_TICKS,
                &mut |call| execute(call),
            );
            let close_invocation = execute(TrapCall::close_invocation(invocation).map_err(kernel)?)
                .and_then(KernelCallSuccess::expect_empty);
            if close_descriptor.is_err() || close_invocation.is_err() {
                return Err(Error::Protocol);
            }
            return decode(request, result?);
        } else {
            RawHandle::INVALID
        };
        let started = execute(
            TrapCall::endpoint_invoke_start(
                self.endpoint,
                operation,
                inline_count,
                inline,
                descriptor_handle,
                0,
                end,
            )
            .map_err(kernel)?,
        )
        .and_then(InvocationStartResult::from_call_success)?;
        let invocation = started.invocation();
        let result = io::take_terminal(
            invocation,
            end,
            self.clock,
            terminal::TERMINAL_CALL_TICKS,
            &mut |call| execute(call),
        );
        let close_invocation = execute(TrapCall::close_invocation(invocation).map_err(kernel)?)
            .and_then(KernelCallSuccess::expect_empty);
        if close_invocation.is_err() {
            return Err(Error::Protocol);
        }
        decode(request, result?)
    }
}

fn decode(
    request: terminal::Request,
    result: InvocationResultEnvelope,
) -> Result<terminal::Reply, Error> {
    terminal::Reply::decode(request, result).map_err(|error| match error {
        terminal::Error::Status(status) => Error::Provider(status),
        terminal::Error::Transport => Error::Kernel(KernelCallError::NonCanonicalSuccess),
        terminal::Error::Shape => Error::Protocol,
    })
}
